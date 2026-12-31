//! Which sung or rapped line of a separated song is worth lifting, and where it fits over the
//! next song.
//!
//! Adapted from ClubCraft (`crates/analysis/src/vocals.rs`, `mashup.rs`, `dsp.rs`,
//! <https://github.com/beneaze/ClubCraft>), copyright (c) 2026 The ClubCraft contributors, licensed
//! under MIT OR Apache-2.0. Licence texts live beside this crate in `LICENSE-CLUBCRAFT-MIT` and
//! `LICENSE-CLUBCRAFT-APACHE`.
//!
//! Inputs are two separated parts (voice and music, at any rate in [`RATES`]) plus beats with
//! certainty from `chilpa-chiltuipa-beats` (which may be drifting, doubtful, or missing). Outputs
//! are liftable lines bounded by silence (never inside a word where word times are given), and
//! placements over the next song ending `0.4` to `1.0` seconds before the next singer starts.
//!
//! This crate opens no file, makes no network request, starts no thread, and keeps no cache.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod dsp;
pub mod error;
pub mod gate;
pub mod grid;
pub mod lines;
pub mod mashup;
pub mod place;
pub mod sound;
pub mod vocals;

pub use error::{Error, Result};
pub use gate::{
    check_voice_gate, check_voice_gate_stereo, VoiceGateOptions, VoiceGateReason, VoiceGateReport,
    DEFAULT_MAX_SIDE_MID_DB, DEFAULT_MAX_SUB_BLEED_SHARE, DEFAULT_MAX_TIME_CORR,
    DEFAULT_MIN_GATE_SCORE, GATE_WEIGHT_ACTIVE_DB, GATE_WEIGHT_TIME_CORR, GATE_WEIGHT_VBAND_DB,
};
pub use grid::{BeatGrid, BeatTrack, BEAT_CERTAINTY_MIN, FALLBACK_BPM, GRID_CERTAINTY_MIN, STEADY_CV_MAX};
pub use lines::{
    find_lines, find_lines_with, FoundLines, LiftedLine, LineOptions, LineReason,
    BAR_PAUSE_MIN_S, BREATH_MIN_S, PREFERRED_MAX_S, PREFERRED_MIN_S, SILENCE_STEP_S,
    WORD_FALL_DB, WORD_TAIL_MAX_S,
};
pub use mashup::{
    bar_consonance, tempo_ratio, BarFeatures, MashupFeatures, CONSONANCE, FEATURE_VERSION,
    KEY_RANGE_MAX, TEMPO_FREE, TEMPO_TOLERANCE, TWO_STEM_BASS_WEIGHT,
};
pub use place::{
    place_line, place_line_with, BarMatch, MatchDiagnostics, MatchOptions, NoFitReason, Placement,
    PlacementResult, GAP_MAX_S, GAP_MIN_S, MIN_HARMONY_BAR_DEFAULT, MIN_HARMONY_DEFAULT,
};
pub use sound::{TwoStems, WordTime, ANALYSIS_RATE_MAX, RATES};
pub use vocals::{compute as compute_vocal_map, PhraseScore, VocalMap, STEPS_PER_BEAT, TIMBRE_BANDS};
