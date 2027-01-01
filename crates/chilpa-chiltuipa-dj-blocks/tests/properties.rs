// Copyright (c) chiltuipa contributors. MIT licence.

use chilpa_chiltuipa_dj_blocks::{
    apply_structure, dsp, from_song_notes, groove_of, naturalness_of, regime_of, rhythm,
    sections_of, send_fx, structure, tension_of, BarFeature, FxKind, MixPlan, MixPlanSummary,
    MusicalMoment, Polyline, StrategyId, TempoMap, TempoSegment, TrackAnalysis, XfCurve,
};
use chilpa_chiltuipa_dj_plan::{Beat, Chroma, SongNotes, Voice};
use proptest::prelude::*;

fn finite_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        -1e6_f32..1e6_f32,
        -200.0_f32..200.0_f32,
        -1.0_f32..1.0_f32,
        Just(0.0_f32),
        Just(-0.0_f32),
        Just(1.0_f32),
        Just(f32::MIN_POSITIVE),
    ]
}

fn bar_strategy() -> impl Strategy<Value = BarFeature> {
    (
        0.0_f32..1000.0,
        0.0_f32..1000.0,
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        prop::option::of(-1.0_f32..2.0),
        prop::array::uniform12(finite_f32()),
    )
        .prop_map(
            |(start, span, rms, low_db, mid_db, high_db, onset, kick, hat, vc, chroma)| {
                BarFeature {
                    start_sec: start,
                    end_sec: start + span.max(0.01),
                    rms: rms.abs(),
                    low_db,
                    mid_db,
                    high_db,
                    onset_density: onset,
                    kick_salience: kick,
                    hat_salience: hat,
                    vocal_presence: kick,
                    vocal_confidence: vc,
                    acoustic_live: hat,
                    ambient_sustained: rms,
                    chroma,
                    ..BarFeature::default()
                }
            },
        )
}

fn moment_strategy() -> impl Strategy<Value = MusicalMoment> {
    (
        0.0_f32..1000.0,
        0.0_f32..2.0,
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        finite_f32(),
        prop::array::uniform12(finite_f32()),
    )
        .prop_map(
            |(start, span, rms, onset, low_onset, attack, sustain, chroma)| MusicalMoment {
                start_sec: start,
                end_sec: start + span.max(0.01),
                rms,
                band_db: [-20.0; 3],
                chroma,
                onset,
                attack_sec: attack,
                low_onset,
                sustain,
                pitch_midi: None,
                vocal_confidence: Some(0.0),
            },
        )
}

fn analysis_strategy() -> impl Strategy<Value = TrackAnalysis> {
    (
        0.0_f32..1000.0,
        prop::collection::vec(0.0_f32..1000.0, 0..32),
        prop::collection::vec(bar_strategy(), 0..40),
        prop::collection::vec(moment_strategy(), 0..40),
        finite_f32(),
        any::<bool>(),
    )
        .prop_map(|(dur, mut beats, mut bars, mut moments, bpm, drums_measured)| {
            beats.sort_by(f32::total_cmp);
            bars.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
            moments.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
            let downbeats: Vec<f32> = beats.iter().step_by(4).copied().collect();
            TrackAnalysis {
                duration_sec: dur,
                tempo: TempoMap {
                    global_bpm: bpm,
                    meter_num: 4,
                    meter_den: 4,
                    segments: vec![TempoSegment {
                        start_beat: 0.0,
                        end_beat: beats.len() as f32,
                        bpm,
                        confidence: 0.8,
                    }],
                    beats,
                    downbeats,
                    pulse_confidence: vec![0.8],
                },
                bars,
                moments,
                drums_measured,
                ..TrackAnalysis::default()
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn structure_detect_never_panics_on_finite_bars(
        mut bars in prop::collection::vec(bar_strategy(), 0..64),
        mut downbeats in prop::collection::vec(finite_f32(), 0..64),
    ) {
        bars.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
        downbeats.sort_by(f32::total_cmp);
        let (sections, phrases) = structure::detect(&mut bars, &downbeats);
        for s in &sections {
            prop_assert!(s.start_sec.is_finite() && s.end_sec.is_finite());
        }
        for p in &phrases {
            prop_assert!(p.time_sec.is_finite() && p.confidence.is_finite());
        }
    }

    #[test]
    fn rhythm_and_regime_and_progression_never_panic_on_finite_inputs(
        a in analysis_strategy(),
        b in analysis_strategy(),
        lo_a in finite_f32(),
        hi_a in finite_f32(),
        lo_b in finite_f32(),
        hi_b in finite_f32(),
        shift_a in finite_f32(),
        shift_b in finite_f32(),
        len in finite_f32(),
    ) {
        let _ = rhythm::supports_grid(&a, lo_a, hi_a);
        let _ = rhythm::groove_compatibility(&a, &b, (lo_a, hi_a), (lo_b, hi_b));
        let _ = groove_of(&a, (lo_a, hi_a), &b, (lo_b, hi_b));
        let _ = regime_of(&a, (lo_a, hi_a), &b, (lo_b, hi_b));
        let sa = Polyline { nodes: vec![(0.0, lo_a), (len.max(0.1), hi_a)] };
        let sb = Polyline { nodes: vec![(0.0, lo_b), (len.max(0.1), hi_b)] };
        let _ = tension_of(&a, &b, &sa, &sb, len, shift_a, shift_b);
    }

    #[test]
    fn naturalness_and_send_fx_never_panic_on_finite_inputs(
        a in analysis_strategy(),
        b in analysis_strategy(),
        length_bars in 0u16..32,
        start_bar in finite_f32(),
        feedback in finite_f32(),
        bpm in finite_f32(),
        decay in finite_f32(),
    ) {
        let mut plan = MixPlan {
            summary: Some(MixPlanSummary {
                strategy: StrategyId::PhraseBlend,
                score: 0.5,
                length_bars,
            }),
            t_in_a: 0.0,
            t_out_a: a.duration_sec,
            t_in_b: 0.0,
            t_end_b: b.duration_sec,
            incoming_start_bar: start_bar,
            clock: Polyline { nodes: vec![(0.0, 0.0), (length_bars.max(1) as f32, 8.0)] },
            ..MixPlan::default()
        };
        let _ = naturalness_of(&plan, &a, &b);
        let _ = send_fx::echo(FxKind::LowCutEcho, 1.0, feedback, bpm);
        let _ = send_fx::reverb(decay);
        send_fx::arrange(&a, &b, &mut plan, 1.0, (0.5, 0.0, true));
    }

    #[test]
    fn dsp_never_panics_on_finite_samples(
        samples in prop::collection::vec(-10.0_f32..10.0, 0..64),
        amount in -2.0_f32..2.0,
        resonance in -1.0_f32..2.0,
        pos in -2.0_f32..2.0,
        db in -120.0_f32..40.0,
    ) {
        let mut iso = dsp::Isolator::new(48_000.0);
        iso.set_resonance(resonance);
        let mut filter = dsp::ChannelFilter::new(48_000.0);
        filter.set_amount(48_000.0, amount);
        filter.set_resonance(resonance);
        let mut lim = dsp::MasterLimiter::new(48_000.0);
        for x in samples {
            let y = iso.process(x);
            let z = filter.process(y);
            let _ = lim.process(z, -z);
        }
        let _ = dsp::db_to_lin(db);
        for curve in [XfCurve::Linear, XfCurve::EqualPower, XfCurve::Cut, XfCurve::Scratch] {
            let _ = dsp::xfader_gains(pos, curve, false);
        }
    }

    #[test]
    fn adapter_never_panics_on_arbitrary_finite_notes(
        duration in -10.0_f64..1000.0,
        beats in prop::option::of(prop::collection::vec(
            (finite_f32(), 0u8..8, -1.0_f64..2.0).prop_map(|(t, place, c)| Beat {
                time: f64::from(t),
                place,
                certainty: c,
            }),
            0..40,
        )),
        level in prop::option::of(prop::collection::vec(-120.0_f64..20.0, 0..200)),
        voices in prop::option::of(prop::collection::vec(
            (finite_f32(), finite_f32(), -1.0_f64..2.0).prop_map(|(a, b, c)| Voice {
                from: f64::from(a),
                to: f64::from(b),
                certainty: c,
            }),
            0..20,
        )),
        chroma in prop::option::of(prop::collection::vec(
            (finite_f32(), finite_f32(), -1.0_f64..2.0, prop::array::uniform12(0.0_f64..1.0)).prop_map(
                |(a, b, c, s)| Chroma {
                    from: f64::from(a),
                    to: f64::from(b),
                    strength: s,
                    certainty: c,
                },
            ),
            0..20,
        )),
    ) {
        let mut notes = SongNotes {
            beats,
            level,
            voices,
            notes: chroma,
            ..SongNotes::default()
        };
        let mut analysis = from_song_notes(duration, &notes);
        if let Some((sections, phrases)) = sections_of(&mut analysis) {
            apply_structure(&mut notes, &sections, &phrases);
        }
        let _ = regime_of(&analysis, (0.0, analysis.duration_sec), &analysis, (0.0, analysis.duration_sec));
        let _ = groove_of(&analysis, (0.0, analysis.duration_sec), &analysis, (0.0, analysis.duration_sec));
    }
}

#[test]
fn empty_very_short_and_beatless_songs_stay_unknown() {
    // Empty song: no notes at all.
    let mut empty = from_song_notes(0.0, &SongNotes::default());
    assert!(sections_of(&mut empty).is_none());
    assert_eq!(regime_of(&empty, (0.0, 10.0), &empty, (0.0, 10.0)), None);
    assert_eq!(groove_of(&empty, (0.0, 10.0), &empty, (0.0, 10.0)), None);
    let source = Polyline { nodes: vec![(0.0, 0.0), (4.0, 8.0)] };
    assert_eq!(tension_of(&empty, &empty, &source, &source, 4.0, 0.0, 0.0), None);
    assert_eq!(naturalness_of(&MixPlan::default(), &empty, &empty), None);

    // Very short song (0.4 s, single beat, no bar).
    let short_notes = SongNotes {
        beats: Some(vec![Beat { time: 0.1, place: 1, certainty: 0.9 }]),
        level: Some(vec![-14.0; 4]),
        ..SongNotes::default()
    };
    let mut short = from_song_notes(0.4, &short_notes);
    assert!(short.bars.is_empty());
    assert!(sections_of(&mut short).is_none());
    assert_eq!(regime_of(&short, (0.0, 0.4), &short, (0.0, 0.4)), None);
    assert_eq!(groove_of(&short, (0.0, 0.4), &short, (0.0, 0.4)), None);
    assert_eq!(short.tempo.global_bpm, 0.0);

    // Beatless song: level present, no beats found.
    let beatless_notes = SongNotes {
        beats: Some(Vec::new()),
        level: Some(vec![-18.0; 300]),
        ..SongNotes::default()
    };
    let mut beatless = from_song_notes(30.0, &beatless_notes);
    assert!(beatless.tempo.beats.is_empty());
    assert_eq!(beatless.tempo.global_bpm, 0.0);
    assert!(sections_of(&mut beatless).is_none());
    assert_eq!(groove_of(&beatless, (0.0, 30.0), &beatless, (0.0, 30.0)), None);
    assert_eq!(regime_of(&beatless, (0.0, 30.0), &beatless, (0.0, 30.0)), None);

    // Song with beats but silent bars: sections stay unknown.
    let silent_notes = SongNotes {
        beats: Some((0..16).map(|i| Beat {
            time: i as f64 * 0.5,
            place: (i % 4) as u8 + 1,
            certainty: 0.9,
        }).collect()),
        level: Some(vec![-80.0; 100]),
        ..SongNotes::default()
    };
    let mut silent = from_song_notes(10.0, &silent_notes);
    assert!(sections_of(&mut silent).is_none());
    assert_eq!(groove_of(&silent, (0.0, 10.0), &silent, (0.0, 10.0)), None);
}
