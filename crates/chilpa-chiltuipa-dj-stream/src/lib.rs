//! Turns a list of songs into one continuous DJ stream.
//!
//! Connects the shared DJ format (`chilpa-chiltuipa-dj`), the planner
//! (`chilpa-chiltuipa-dj-plan`), the two-deck mixer (`chilpa-chiltuipa-mixer`), the beat finder
//! (`chilpa-chiltuipa-beats`), the voice finder (`chilpa-chiltuipa-voices`) and the speed of a song
//! without its pitch (`chilpa-chiltuipa-tempo`) behind one streaming [`AudioSource`] interface. Local files are decoded with Symphonia (the same
//! decoder crate Chilpa uses).
//!
//! Supported changes in this crate: `joined`, `last_hit`, `clean_cut`, `echo_and_drop`, `fade`,
//! and what needs the beats of both songs together: `bass_handover`, `long_blend`, `half_or_double`
//! and `speeding_up`, by the `speed` points of the sheet. Borrowed voices (`music != 1.0`, #518) are
//! kept in the shared sheet format and refused with a clear error naming the field.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

pub mod convert;
pub mod echo;
pub mod error;
pub mod look;
pub mod loudness;
mod pace;
pub mod pairs;
pub mod render;
pub mod resample;
pub mod set;
pub mod source;
pub mod wav;

pub use convert::{notes_to_plan, plan_songs, sheet_from_plan, validate_supported};
pub use error::{sanitize_terminal_text, Error, Result};
pub use look::{look_file, look_source, LookOptions};
pub use loudness::{marks_and_ending, LoudnessResult, Meter};
pub use render::{
    check_song_duration, prepare_sheet_files, render_pass, render_sheet_files, render_sheet_with_sources,
    resolve_song_path, ChangeReport, DeckReader, RenderOptions, RenderReport,
};
pub use resample::Resampler;
pub use source::{
    alac_bits_from_extra_data, choose_pass_sample_out, detect_container_kind, downmix_mono_f32, duration_from_params,
    is_duration_exact, normalize_channels, AudioFormat, AudioSource, ContainerKind, FileSource, ReadState,
};
pub use wav::{RawSink, SampleOut, StreamSink, VecSink, WavSink};
