//! Tests that translation keeps unknown fields unknown, reports gaps/untranslated fields, and rejects bad inputs.
mod common;
use chilpa_chiltuipa_dj_plan::{EndingKind, Place, Song, SongNotes};
use chilpa_chiltuipa_mixless::{
    from_mixplan, plan_pair, plan_queue, to_analysis, AnalysisOptions, Error, Gap, MixPlan, PlannerOptions,
    Untranslated,
};
use common::Made;

#[test]
fn unanalysed_song_keeps_unknown_fields_empty_and_lists_gaps() {
    let song = Song { id: 7, file: "unknown.flac".into(), length: 180.0, ..Song::default() };
    let report = to_analysis(&song, &AnalysisOptions::default()).unwrap();
    let a = &report.analysis;
    assert!(a.partial);
    assert_eq!(a.tempo.global_bpm, 0.0);
    assert!(a.tempo.beats.is_empty());
    assert!(a.tempo.downbeats.is_empty());
    assert!(a.tempo.segments.is_empty());
    assert!(a.bars.is_empty());
    assert!(a.tonal_frames.is_empty());
    assert!(a.moments.is_empty());
    assert!(a.stems.is_none());
    assert_eq!(a.key, None);
    assert_eq!(a.camelot, None);
    assert_eq!(a.key_confidence, 0.0);
    assert!(report.gaps.contains(&Gap::BeatsMissing));
    assert!(report.gaps.contains(&Gap::DownbeatsMissing));
    assert!(report.gaps.contains(&Gap::TempoUnmeasured));
    assert!(report.gaps.contains(&Gap::MeterAssumed));
    assert!(report.gaps.contains(&Gap::MomentsAbsent));
    assert!(report.gaps.contains(&Gap::StemsAbsent));
}

#[test]
fn unknown_voices_are_marked_conservative_not_silent() {
    let mut song = Made::default().song();
    song.notes.voices = None;
    let report = to_analysis(&song, &AnalysisOptions::default()).unwrap();
    assert!(report.analysis.partial);
    assert!(report.gaps.contains(&Gap::VoicesUnknownMarkedRisky));
    assert!(!report.analysis.bars.is_empty());
    assert!(report.analysis.bars.iter().all(|b| b.vocal_presence == 1.0 && b.vocal_confidence.is_none()));
}

#[test]
fn album_as_is_ending_and_loudness_gaps_are_recorded() {
    let mut song = Made {
        ending: EndingKind::LongChord,
        album: Some(Place { album: 3, number: 1 }),
        as_is: true,
        ..Made::default()
    }
    .song();
    song.notes.loudness = Some(-11.0);
    let report = to_analysis(&song, &AnalysisOptions::default()).unwrap();
    for expected in [
        Gap::LoudnessUnused,
        Gap::EndingUnused,
        Gap::AlbumUnused,
        Gap::AsIsUnused,
        Gap::KickAndPercussionAbsent,
        Gap::SpectralBandsUnmeasured,
        Gap::SectionsUnlabeled,
        Gap::PhraseNoveltyAbsent,
    ] {
        assert!(report.gaps.contains(&expected), "missing gap {expected:?}");
    }
}

#[test]
fn invalid_song_metadata_is_rejected() {
    let opts = AnalysisOptions::default();
    let bad_id = Song { id: u64::MAX, length: 60.0, ..Song::default() };
    assert_eq!(to_analysis(&bad_id, &opts).unwrap_err(), Error::InvalidSongId(u64::MAX));
    for len in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        let s = Song { id: 1, length: len, ..Song::default() };
        assert!(matches!(to_analysis(&s, &opts).unwrap_err(), Error::InvalidDuration(_)));
    }
    let ok = Song { id: 1, length: 60.0, ..Song::default() };
    assert_eq!(to_analysis(&ok, &AnalysisOptions { sample_rate: 0 }).unwrap_err(), Error::InvalidSampleRate);
}

#[test]
fn full_song_is_deterministic_and_has_estimated_key() {
    let song = Made { key: 0, bpm: 120.0, ..Made::default() }.song();
    let r1 = to_analysis(&song, &AnalysisOptions::default()).unwrap();
    let r2 = to_analysis(&song, &AnalysisOptions::default()).unwrap();
    assert!(!r1.analysis.partial);
    assert!((r1.analysis.tempo.global_bpm - 120.0).abs() < 0.5);
    assert_eq!(r1.analysis.camelot, Some("8B".to_string()));
    assert_eq!(r1.analysis.tempo.beats, r2.analysis.tempo.beats);
    assert_eq!(r1.analysis.bars.len(), r2.analysis.bars.len());
    assert_eq!(r1.gaps, r2.gaps);
}

#[test]
fn failure_and_pitch_shift_are_reported_when_translating_back() {
    let (old, new) = (Made { id: 1, ..Made::default() }.song(), Made { id: 2, ..Made::default() }.song());
    let oa = to_analysis(&old, &AnalysisOptions::default()).unwrap().analysis;
    let na = to_analysis(&new, &AnalysisOptions::default()).unwrap().analysis;
    let mut mp = MixPlan { failure_reason: Some("no safe window".into()), ..MixPlan::default() };
    mp.lanes.pitch_b = mixless_protocol::Polyline::constant(2.0);
    let report = from_mixplan(&old, &new, &oa, &na, &mp);
    assert!(report.plan.between);
    assert!(report.untranslated.contains(&Untranslated::FailureReason));
    assert!(report.untranslated.contains(&Untranslated::PitchShift));
    assert!(report.warnings.iter().any(|w| w.contains("pitch")));
    assert!(report.warnings.iter().any(|w| w.contains("failed")));
}

#[test]
fn queue_and_pair_planning_succeed_deterministically() {
    let songs = [
        Made { id: 1, bpm: 120.0, key: 0, ..Made::default() }.song(),
        Made { id: 2, bpm: 122.0, key: 7, ..Made::default() }.song(),
        Made { id: 3, bpm: 124.0, key: 0, ..Made::default() }.song(),
    ];
    let opts = AnalysisOptions::default();
    let po = PlannerOptions::default();
    let s1 = plan_queue(&songs, &opts, &po).unwrap();
    let s2 = plan_queue(&songs, &opts, &po).unwrap();
    assert_eq!(s1.sheet.songs.len(), 3);
    assert_eq!(s1.sheet.changes.len(), 2);
    assert_eq!(s1.plans.len(), 2);
    assert_eq!(s1, s2);
    let p = plan_pair(&songs[0], &songs[1], &opts, &po).unwrap();
    assert_eq!((p.plan.old, p.plan.new), (1, 2));
}

#[test]
fn default_song_notes_never_panic_through_mixless() {
    let a = Song { id: 1, length: 180.0, notes: SongNotes::default(), ..Song::default() };
    let b = Song { id: 2, length: 180.0, notes: SongNotes::default(), ..Song::default() };
    let r = plan_pair(&a, &b, &AnalysisOptions::default(), &PlannerOptions::default()).unwrap();
    assert!(r.plan.between);
}
