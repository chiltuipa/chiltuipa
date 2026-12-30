//! Live DJ session state: recent history, skip steering, and LUFS leveling.
//!
//! Song Swarm leveling defaults on (`leveling: true`), targeting
//! [`DEFAULT_TARGET_LUFS`] via [`DjSession::gain_db_for`]. Callers that want
//! bit-perfect output can disable it with `.with_leveling(false, ...)`.

use crate::dj::{pick_next, Candidate, DjMeta, DjScore, Recipe};
use crate::SoundVec;
use std::collections::VecDeque;

/// Default maximum number of recently played/skipped track IDs remembered.
pub const DEFAULT_MAX_RECENT: usize = 32;
/// Maximum number of skipped track vectors kept for skip steering.
pub const MAX_AVOID: usize = 8;
/// Default loudness target in LUFS when leveling is enabled.
pub const DEFAULT_TARGET_LUFS: f32 = -14.0;
/// Minimum leveling adjustment in dB.
pub const MIN_GAIN_DB: f32 = -12.0;
/// Maximum leveling adjustment in dB.
pub const MAX_GAIN_DB: f32 = 6.0;

/// Stateful helper that steers next-track selection during an active DJ session.
#[derive(Clone, Debug)]
pub struct DjSession {
    pub recipe: Recipe,
    recent: VecDeque<i64>,
    max_recent: usize,
    avoid: Vec<SoundVec>,
    leveling: bool,
    target_lufs: f32,
}

impl DjSession {
    /// Creates a new session with Song Swarm LUFS leveling enabled by default.
    pub fn new(recipe: Recipe) -> Self {
        Self {
            recipe,
            recent: VecDeque::new(),
            max_recent: DEFAULT_MAX_RECENT,
            avoid: Vec::new(),
            leveling: true,
            target_lufs: DEFAULT_TARGET_LUFS,
        }
    }

    /// Configures LUFS leveling and target loudness.
    pub fn with_leveling(mut self, leveling: bool, target_lufs: f32) -> Self {
        self.leveling = leveling;
        self.target_lufs = if target_lufs.is_finite() {
            target_lufs
        } else {
            DEFAULT_TARGET_LUFS
        };
        self
    }

    /// Sets the cap on remembered recently played/skipped track IDs.
    pub fn with_max_recent(mut self, max_recent: usize) -> Self {
        self.max_recent = max_recent;
        while self.recent.len() > self.max_recent {
            self.recent.pop_front();
        }
        self
    }

    /// Whether LUFS leveling is enabled.
    pub fn leveling(&self) -> bool {
        self.leveling
    }

    /// Target loudness in LUFS used when leveling is enabled.
    pub fn target_lufs(&self) -> f32 {
        self.target_lufs
    }

    /// Remembered recent track IDs (played or skipped), oldest first.
    pub fn recent(&self) -> &VecDeque<i64> {
        &self.recent
    }

    /// Recently skipped sound vectors used to steer away from similar tracks (capped at [`MAX_AVOID`]).
    pub fn avoid(&self) -> &[SoundVec] {
        &self.avoid
    }

    /// Records a track that was played.
    pub fn on_played(&mut self, track_id: i64) {
        self.push_recent(track_id);
    }

    /// Records a skipped track into both `recent` and `avoid` (capped at [`MAX_AVOID`]).
    pub fn on_skip(&mut self, track_id: i64, vec: SoundVec) {
        self.push_recent(track_id);
        if self.avoid.len() >= MAX_AVOID {
            let overflow = self.avoid.len() + 1 - MAX_AVOID;
            self.avoid.drain(0..overflow);
        }
        self.avoid.push(vec);
    }

    /// Returns the gain adjustment in dB for a track's integrated LUFS.
    ///
    /// Always returns `0.0` when leveling is disabled or `lufs` is `None`/non-finite.
    /// Otherwise returns `(target_lufs - lufs).clamp(-12.0, 6.0)`.
    pub fn gain_db_for(&self, lufs: Option<f32>) -> f32 {
        if !self.leveling {
            return 0.0;
        }
        let Some(measured) = lufs.filter(|v| v.is_finite()) else {
            return 0.0;
        };
        (self.target_lufs - measured).clamp(MIN_GAIN_DB, MAX_GAIN_DB)
    }

    /// Chooses the next track from `candidates`, excluding recent/skipped IDs
    /// and steering away from skipped sound vectors.
    pub fn choose_next(
        &self,
        from_id: i64,
        from_vec: &SoundVec,
        from_meta: &DjMeta,
        candidates: &[Candidate<'_>],
    ) -> Option<(i64, DjScore)> {
        let recent_ids: Vec<i64> = self.recent.iter().copied().collect();
        let avoid_refs: Vec<&SoundVec> = self.avoid.iter().collect();
        pick_next(
            from_id,
            from_vec,
            from_meta,
            candidates,
            &self.recipe,
            &recent_ids,
            &avoid_refs,
        )
    }

    fn push_recent(&mut self, track_id: i64) {
        if self.max_recent == 0 {
            return;
        }
        if self.recent.back() == Some(&track_id) {
            return;
        }
        if self.recent.len() >= self.max_recent {
            let overflow = self.recent.len() + 1 - self.max_recent;
            self.recent.drain(0..overflow);
        }
        self.recent.push_back(track_id);
    }
}
