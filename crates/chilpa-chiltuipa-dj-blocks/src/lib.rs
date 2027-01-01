// Copyright (c) chiltuipa contributors. MIT licence.

//! Standalone DJ analysis and DSP building blocks taken as separate MPL-2.0
//! files from `mixless`, together with a thin MIT adapter for this
//! repository's `SongNotes`, beat and voice types.
//!
//! No planner, no sound output, no C++, no ONNX Runtime and no network calls.
//! Missing evidence stays unknown rather than being invented.
#![forbid(unsafe_code)]

pub mod adapt;
pub mod dsp;
pub mod naturalness;
pub mod progression;
pub mod protocol;
pub mod regime;
pub mod rhythm;
pub mod send_fx;
pub mod structure;
pub mod support;

pub use adapt::{
    apply_structure, from_song, from_song_notes, groove_of, naturalness_of, notes_from_parts,
    regime_of, sections_of, sections_to_marks, tension_of,
};
pub use protocol::{
    BarFeature, FxKind, MixPlan, MixPlanSummary, MixStage, MusicalMoment, PhraseBoundary, Polyline,
    Section, SectionLabel, SendFx, StemAnalysis, StemFrame, StrategyId, TempoMap, TempoSegment,
    TrackAnalysis, XfCurve,
};
pub use regime::AcousticRegime;
pub use send_fx::CutTailFacts;
