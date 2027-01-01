// Copyright (c) chiltuipa contributors. MIT licence.

use chilpa_chiltuipa_beats::{Beat as FoundBeat, Found as BeatsFound, Notes, Phrase};
use chilpa_chiltuipa_dj_blocks::{
    apply_structure, from_song, from_song_notes, groove_of, naturalness_of, notes_from_parts,
    regime_of, rhythm, sections_of, sections_to_marks, tension_of, AcousticRegime, BarFeature,
    MixPlan, MixPlanSummary, MusicalMoment, PhraseBoundary, Polyline, Section, SectionLabel,
    StemAnalysis, StemFrame, StrategyId, TempoMap, TrackAnalysis,
};
use chilpa_chiltuipa_dj_plan::{Beat, Chroma, Mark, Song, SongNotes, Voice, LEVEL_SECONDS};
use chilpa_chiltuipa_voices::{Found as VoicesFound, Voice as FoundVoice};

fn track_with_early_last_beat() -> TrackAnalysis {
    let beats: Vec<f32> = (0..20).map(|i| i as f32 * 0.5).collect(); // ends at 9.5 s
    let moments: Vec<MusicalMoment> = (0..60)
        .map(|i| {
            let sec = 10.0 + i as f32 * 0.5; // well past the last beat
            MusicalMoment {
                start_sec: sec,
                end_sec: sec + 0.05,
                rms: 0.25,
                band_db: [-18.0; 3],
                chroma: [0.0; 12],
                onset: 0.9,
                attack_sec: sec + 0.03,
                low_onset: 0.8,
                sustain: 0.0,
                pitch_midi: None,
                vocal_confidence: Some(0.0),
            }
        })
        .collect();
    TrackAnalysis {
        duration_sec: 45.0,
        tempo: TempoMap {
            global_bpm: 120.0,
            meter_num: 4,
            meter_den: 4,
            beats,
            downbeats: vec![0.0, 2.0, 4.0, 6.0, 8.0],
            ..TempoMap::default()
        },
        moments,
        drums_measured: true,
        ..TrackAnalysis::default()
    }
}

#[test]
fn groove_does_not_panic_when_last_beat_is_long_before_song_end() {
    let song = track_with_early_last_beat();
    // Window starts strictly after the last beat (9.5 s) and runs toward the end (45.0 s).
    let tail_score = rhythm::groove_compatibility(&song, &song, (15.0, 40.0), (15.0, 40.0));
    assert!(tail_score.is_finite());
    assert!((0.0..=1.0).contains(&tail_score));

    // Full window spanning both the beaten region and the long beatless tail.
    let full_score = groove_of(&song, (0.0, 45.0), &song, (15.0, 40.0));
    assert!(full_score.is_some_and(|v| v.is_finite() && (0.0..=1.0).contains(&v)));
}

#[test]
fn adapter_translates_beats_voices_and_notes_and_back() {
    let beats_found = BeatsFound {
        beats: (0..32)
            .map(|i| FoundBeat {
                time: i as f64 * 0.5,
                place: (i % 4) as u8 + 1,
                certainty: 0.9,
                place_certainty: 0.85,
            })
            .collect(),
        phrases: vec![Phrase {
            time: 0.0,
            bars: 8,
            certainty: 0.8,
        }],
        notes: vec![Notes {
            from: 0.0,
            to: 16.0,
            strength: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        }],
    };
    let voices_found = VoicesFound {
        voices: vec![FoundVoice {
            from: 4.0,
            to: 8.0,
            certainty: 0.9,
        }],
        places: Vec::new(),
    };
    let level = vec![-12.0; (16.0 / LEVEL_SECONDS) as usize];

    let mut notes = notes_from_parts(Some(&beats_found), Some(&voices_found), Some(&level));
    let mut analysis = from_song_notes(16.0, &notes);
    assert_eq!(analysis.bars.len(), 7);
    assert!((analysis.tempo.global_bpm - 120.0).abs() < 0.5);
    assert_eq!(analysis.bars[0].vocal_confidence, Some(0.0));
    assert!(analysis.bars[2].vocal_presence > 0.9);
    assert_eq!(analysis.moments.len(), 1);
    assert_eq!(analysis.moments[0].onset, 0.0);

    // Groove stays honestly unknown because SongNotes does not carry drum onsets.
    assert_eq!(groove_of(&analysis, (0.0, 16.0), &analysis, (0.0, 16.0)), None);
    // Harmonic tension works from the translated chroma slices.
    let source = Polyline {
        nodes: vec![(0.0, 0.0), (4.0, 12.0)],
    };
    let same_key = tension_of(&analysis, &analysis, &source, &source, 4.0, 0.0, 0.0);
    let clash_key = tension_of(&analysis, &analysis, &source, &source, 4.0, 0.0, 1.0);
    assert!(same_key.is_some_and(|v| v < 0.2));
    assert!(clash_key.is_some_and(|v| v > 0.5));

    // Regime and naturalness stay honestly unknown because SongNotes has no drum measurements.
    assert_eq!(regime_of(&analysis, (0.0, 12.0), &analysis, (0.0, 12.0)), None);
    let plan = MixPlan {
        summary: Some(MixPlanSummary {
            strategy: StrategyId::PhraseBlend,
            score: 0.7,
            length_bars: 4,
        }),
        t_in_a: 0.0,
        t_out_a: 12.0,
        t_in_b: 0.0,
        t_end_b: 12.0,
        clock: Polyline {
            nodes: vec![(0.0, 0.0), (4.0, 8.0)],
        },
        ..MixPlan::default()
    };
    assert_eq!(naturalness_of(&plan, &analysis, &analysis), None);

    let (sections, phrases) = sections_of(&mut analysis).expect("audible bars yield sections");
    assert!(!sections.is_empty());
    let orig_phrases = notes.phrases.clone();
    apply_structure(&mut notes, &sections, &phrases);
    assert_eq!(notes.marks.first_sound, None);
    assert_eq!(notes.marks.last_sound, None);
    assert_eq!(notes.phrases, orig_phrases);

    // Round-trip marks from an explicit intro/body/outro section list.
    let synthetic = vec![
        Section {
            start_sec: 0.0,
            end_sec: 8.0,
            label: SectionLabel::Intro,
        },
        Section {
            start_sec: 8.0,
            end_sec: 24.0,
            label: SectionLabel::Chorus,
        },
        Section {
            start_sec: 24.0,
            end_sec: 32.0,
            label: SectionLabel::Outro,
        },
    ];
    let marks = sections_to_marks(&synthetic);
    assert_eq!(marks.first_sound, None);
    assert_eq!(marks.last_sound, None);
    assert_eq!(marks.intro_end.map(|m| m.time), Some(8.0));
    assert_eq!(marks.outro_start.map(|m| m.time), Some(24.0));
    apply_structure(&mut notes, &synthetic, &[]);
    assert_eq!(notes.marks.intro_end.map(|m| m.time), Some(8.0));
    assert_eq!(notes.marks.outro_start.map(|m| m.time), Some(24.0));
}

#[test]
fn measured_bars_return_regime_while_unmeasured_adapter_bars_return_none() {
    let beats_notes = SongNotes {
        beats: Some(
            (0..32)
                .map(|i| Beat {
                    time: i as f64 * 0.5,
                    place: (i % 4) as u8 + 1,
                    certainty: 0.95,
                })
                .collect(),
        ),
        level: Some(vec![-12.0; (16.0 / LEVEL_SECONDS) as usize]),
        ..SongNotes::default()
    };
    let unmeasured = from_song_notes(16.0, &beats_notes);
    assert!(!unmeasured.drums_measured);
    assert_eq!(
        regime_of(&unmeasured, (0.0, 12.0), &unmeasured, (0.0, 12.0)),
        None
    );

    let plan = MixPlan {
        summary: Some(MixPlanSummary {
            strategy: StrategyId::PhraseBlend,
            score: 0.7,
            length_bars: 4,
        }),
        t_in_a: 0.0,
        t_out_a: 12.0,
        t_in_b: 0.0,
        t_end_b: 12.0,
        clock: Polyline {
            nodes: vec![(0.0, 0.0), (4.0, 8.0)],
        },
        ..MixPlan::default()
    };
    assert_eq!(naturalness_of(&plan, &unmeasured, &unmeasured), None);

    let bar_sec = 2.0;
    let measured = TrackAnalysis {
        duration_sec: 16.0,
        tempo: TempoMap {
            global_bpm: 120.0,
            meter_num: 4,
            meter_den: 4,
            beats: (0..=32).map(|i| i as f32 * 0.5).collect(),
            downbeats: (0..=8).map(|i| i as f32 * bar_sec).collect(),
            ..TempoMap::default()
        },
        bars: (0..8)
            .map(|i| BarFeature {
                bar_index: i as u32,
                start_sec: i as f32 * bar_sec,
                end_sec: (i + 1) as f32 * bar_sec,
                rms: 0.25,
                low_db: -12.0,
                mid_db: -14.0,
                high_db: -18.0,
                onset_density: 4.0,
                kick_salience: 0.9,
                hat_salience: 0.6,
                vocal_presence: 0.0,
                vocal_confidence: Some(0.0),
                ..BarFeature::default()
            })
            .collect(),
        drums_measured: true,
        ..TrackAnalysis::default()
    };
    assert_eq!(
        regime_of(&measured, (0.0, 12.0), &measured, (0.0, 12.0)),
        Some(AcousticRegime::QuantizedPulse)
    );
    assert!(naturalness_of(&plan, &measured, &measured).is_some());

    // Drum stem frames also supply drum evidence without bar-level flag.
    let mut with_stems = unmeasured.clone();
    with_stems.stems = Some(StemAnalysis {
        frames: (0..240)
            .map(|i| StemFrame {
                start_sec: i as f32 * 0.05,
                end_sec: (i + 1) as f32 * 0.05,
                rms: [0.0, 0.25, 0.1],
                ..StemFrame::default()
            })
            .collect(),
    });
    assert_eq!(
        regime_of(&with_stems, (0.0, 12.0), &with_stems, (0.0, 12.0)),
        Some(AcousticRegime::QuantizedPulse)
    );
}

#[test]
fn beatless_intro_and_ending_do_not_write_sound_bound_marks() {
    // Audible level across the whole 30 s, beats only in [6.0, 22.0).
    let mut notes = SongNotes {
        beats: Some(
            (0..32)
                .map(|i| Beat {
                    time: 6.0 + i as f64 * 0.5,
                    place: (i % 4) as u8 + 1,
                    certainty: 0.9,
                })
                .collect(),
        ),
        level: Some(vec![-12.0; (30.0 / LEVEL_SECONDS) as usize]),
        ..SongNotes::default()
    };
    let mut analysis = from_song_notes(30.0, &notes);
    let (sections, phrases) = sections_of(&mut analysis).expect("audible bars yield sections");
    assert!(!sections.is_empty());

    let marks = sections_to_marks(&sections);
    assert_eq!(marks.first_sound, None);
    assert_eq!(marks.last_sound, None);

    apply_structure(&mut notes, &sections, &phrases);
    assert_eq!(notes.marks.first_sound, None);
    assert_eq!(notes.marks.last_sound, None);
}

#[test]
fn apply_structure_preserves_existing_marks_and_phrases_unless_more_certain() {
    let synthetic = vec![
        Section {
            start_sec: 0.0,
            end_sec: 8.0,
            label: SectionLabel::Intro,
        },
        Section {
            start_sec: 8.0,
            end_sec: 24.0,
            label: SectionLabel::Chorus,
        },
        Section {
            start_sec: 24.0,
            end_sec: 32.0,
            label: SectionLabel::Outro,
        },
    ];
    let new_phrases = vec![PhraseBoundary {
        time_sec: 16.0,
        confidence: 0.9,
        novelty: 0.5,
    }];
    let existing_phrases = vec![Mark {
        time: 4.0,
        certainty: 0.5,
    }];
    let mut notes = SongNotes {
        phrases: Some(existing_phrases.clone()),
        ..SongNotes::default()
    };
    notes.marks.first_sound = Some(Mark {
        time: 0.2,
        certainty: 0.5,
    });
    notes.marks.last_sound = Some(Mark {
        time: 31.8,
        certainty: 0.5,
    });
    // Higher and equal certainty marks must be kept.
    notes.marks.intro_end = Some(Mark {
        time: 6.0,
        certainty: 0.8,
    });
    notes.marks.outro_start = Some(Mark {
        time: 26.0,
        certainty: 0.65,
    });

    apply_structure(&mut notes, &synthetic, &new_phrases);
    assert_eq!(notes.marks.first_sound.map(|m| m.time), Some(0.2));
    assert_eq!(notes.marks.last_sound.map(|m| m.time), Some(31.8));
    assert_eq!(notes.marks.intro_end.map(|m| m.time), Some(6.0));
    assert_eq!(notes.marks.outro_start.map(|m| m.time), Some(26.0));
    assert_eq!(notes.phrases.as_deref(), Some(existing_phrases.as_slice()));

    // Lower certainty marks are replaced; empty phrase list is populated.
    notes.marks.intro_end = Some(Mark {
        time: 5.0,
        certainty: 0.4,
    });
    notes.marks.outro_start = Some(Mark {
        time: 27.0,
        certainty: 0.4,
    });
    notes.phrases = Some(Vec::new());
    apply_structure(&mut notes, &synthetic, &new_phrases);
    assert_eq!(notes.marks.intro_end.map(|m| m.time), Some(8.0));
    assert_eq!(notes.marks.outro_start.map(|m| m.time), Some(24.0));
    assert_eq!(notes.phrases.as_ref().map(Vec::len), Some(1));
    assert_eq!(notes.phrases.as_ref().and_then(|p| p.first()).map(|m| m.time), Some(16.0));
}

#[test]
fn missing_voices_stay_conservatively_unknown_and_naturalness_checks_summary() {
    let song = Song {
        length: 12.0,
        notes: SongNotes {
            beats: Some(
                (0..24)
                    .map(|i| Beat {
                        time: i as f64 * 0.5,
                        place: (i % 4) as u8 + 1,
                        certainty: 0.9,
                    })
                    .collect(),
            ),
            voices: None,
            notes: Some(vec![Chroma {
                from: 0.0,
                to: 12.0,
                strength: [0.5; 12],
                certainty: 0.9,
            }]),
            level: Some(vec![-14.0; 120]),
            ..SongNotes::default()
        },
        ..Song::default()
    };
    let mut analysis = from_song(&song);
    assert!(!analysis.bars.is_empty());
    assert!(!analysis.drums_measured);
    assert!(analysis.bars.iter().all(|b| b.vocal_presence == 1.0 && b.vocal_confidence.is_none()));

    let mut plan = MixPlan::default();
    assert_eq!(naturalness_of(&plan, &analysis, &analysis), None);
    plan.summary = Some(MixPlanSummary {
        strategy: StrategyId::PhraseBlend,
        score: 0.7,
        length_bars: 4,
    });
    plan.t_out_a = 12.0;
    plan.t_end_b = 12.0;
    plan.clock = Polyline {
        nodes: vec![(0.0, 0.0), (4.0, 8.0)],
    };
    // Still None while drums were not measured.
    assert_eq!(naturalness_of(&plan, &analysis, &analysis), None);

    analysis.drums_measured = true;
    let (fluidity, cost) = naturalness_of(&plan, &analysis, &analysis).expect("measured bars with summary");
    assert!((0.0..=1.0).contains(&fluidity));
    assert!((0.0..=0.14).contains(&cost));

    // Ignored low-certainty voice does not clear unknown flag if voices is None,
    // and when voices is Some([]) it marks bars as looked-at and silent.
    let looked = SongNotes {
        voices: Some(vec![Voice {
            from: 0.0,
            to: 4.0,
            certainty: 0.1,
        }]),
        ..song.notes.clone()
    };
    let a_looked = from_song_notes(12.0, &looked);
    assert!(a_looked.bars.iter().all(|b| b.vocal_presence == 0.0 && b.vocal_confidence == Some(0.0)));
}
