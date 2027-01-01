// Copyright (c) chiltuipa contributors. MIT licence.

use chilpa_chiltuipa_beats::{Beat as FoundBeat, Found as BeatsFound, Notes, Phrase};
use chilpa_chiltuipa_dj_blocks::{
    apply_structure, from_song, from_song_notes, groove_of, naturalness_of, notes_from_parts,
    regime_of, rhythm, sections_of, sections_to_marks, tension_of, AcousticRegime, MixPlan,
    MixPlanSummary, MusicalMoment, Polyline, Section, SectionLabel, StrategyId, TempoMap,
    TrackAnalysis,
};
use chilpa_chiltuipa_dj_plan::{Beat, Chroma, Song, SongNotes, Voice, LEVEL_SECONDS};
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

    // Regime sees real bars (no invented kick salience -> BeatlessFlow).
    assert_eq!(
        regime_of(&analysis, (0.0, 12.0), &analysis, (0.0, 12.0)),
        Some(AcousticRegime::BeatlessFlow)
    );

    let (sections, phrases) = sections_of(&mut analysis).expect("audible bars yield sections");
    assert!(!sections.is_empty());
    apply_structure(&mut notes, &sections, &phrases);
    assert!(notes.marks.first_sound.is_some());
    assert!(notes.marks.last_sound.is_some());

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
    assert_eq!(marks.intro_end.map(|m| m.time), Some(8.0));
    assert_eq!(marks.outro_start.map(|m| m.time), Some(24.0));
    apply_structure(&mut notes, &synthetic, &[]);
    assert_eq!(notes.marks.intro_end.map(|m| m.time), Some(8.0));
    assert_eq!(notes.marks.outro_start.map(|m| m.time), Some(24.0));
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
    let analysis = from_song(&song);
    assert!(!analysis.bars.is_empty());
    assert!(analysis.bars.iter().all(|b| b.vocal_presence == 1.0 && b.vocal_confidence.is_none()));

    let mut plan = MixPlan::default();
    assert_eq!(naturalness_of(&plan, &analysis, &analysis), None);
    plan.summary = Some(MixPlanSummary {
        strategy: StrategyId::PhraseBlend,
        score: 0.7,
        length_bars: 4,
    });
    plan.clock = Polyline {
        nodes: vec![(0.0, 0.0), (4.0, 8.0)],
    };
    let (fluidity, cost) = naturalness_of(&plan, &analysis, &analysis).expect("plan with bars");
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
