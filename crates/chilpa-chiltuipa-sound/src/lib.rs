//! Compact acoustic similarity features, cache database, and ranking for Song Swarm.
//!
//! Computes a fixed 48-float feature vector per track from a 30 s middle window
//! resampled to mono 22 050 Hz, stores it in a standalone `chiltuipa-sound.db`
//! SQLite database (WAL mode, never touching Chilpa's library DB), and maps
//! weighted acoustic distances to the `1..=1000` nearness scale consumed by
//! `chilpa-chiltuipa-mix`.

pub mod decode;
pub mod distance;
pub mod dj;
pub mod features;
pub mod indexer;
pub mod session;
pub mod store;

pub use distance::{distance, nearness_from_distance, nearest_for_seed, FeatureStats, DEFAULT_EXP_K, MAX_NEARNESS_RESULTS, MIN_NEARNESS};
pub use dj::{bpm_score, camelot_score, lufs_score, octave_bpm_delta, pick_next, score_transition, Arc, Candidate, DjMeta, DjScore, Recipe};
pub use features::{extract_features, extract_features_from_file};
pub use indexer::{index_batch, IndexItem, IndexSummary};
pub use session::{DjSession, DEFAULT_MAX_RECENT, DEFAULT_TARGET_LUFS, MAX_AVOID, MAX_GAIN_DB, MIN_GAIN_DB};
pub use store::{SoundEntry, SoundStore, StoreError};

/// Crate-local result alias defaulting to [`StoreError`].
pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Bump whenever feature layout or extraction math changes so stale rows re-index.
pub const ALGO_VER: u32 = 1;
/// Number of `f32` values in each track's feature vector (192 bytes raw).
pub const VECTOR_LEN: usize = 48;
/// Target mono sample rate for analysis.
pub const TARGET_SR: u32 = 22_050;
/// Length of the centered analysis window in seconds.
pub const WINDOW_SECS: f32 = 30.0;
/// Tracks shorter than this are decoded in full instead of taking a centered slice.
pub const SHORT_TRACK_SECS: f32 = 45.0;
/// File name of the chiltuipa-owned acoustic cache database.
pub const DB_FILE: &str = "chiltuipa-sound.db";

/// Fixed-size acoustic fingerprint:
/// - `0..20`: timbre — mean (0..10) and std (10..20) of MFCC coefficients 1..=10
/// - `20..26`: spectral shape — mean and std of centroid, 85% rolloff, flatness
/// - `26..32`: spectral contrast — mean peak-minus-valley across 6 octave bands
/// - `32..44`: chroma — L2-normalized 12-bin pitch-class profile
/// - `44..48`: rhythm & dynamics — BPM (folded to 60..180), onset mean, onset std, crest factor (dB)
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundVec(pub [f32; VECTOR_LEN]);

impl Default for SoundVec {
    fn default() -> Self {
        Self([0.0; VECTOR_LEN])
    }
}

impl SoundVec {
    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.0)
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != VECTOR_LEN * std::mem::size_of::<f32>() {
            return None;
        }
        let mut arr = [0.0f32; VECTOR_LEN];
        let (chunks, _) = bytes.as_chunks::<4>();
        for (dst, &chunk) in arr.iter_mut().zip(chunks) {
            *dst = f32::from_le_bytes(chunk);
        }
        let vec = Self(arr);
        vec.is_finite().then_some(vec)
    }

    pub fn is_finite(&self) -> bool {
        self.0.iter().all(|v| v.is_finite())
    }
}
