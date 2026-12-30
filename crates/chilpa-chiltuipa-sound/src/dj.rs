//! Pure-Rust DJ transition scoring and next-track sequencing.
//!
//! Combines acoustic similarity from [`mod@crate::distance`] with optional Camelot
//! wheel compatibility, octave-aware BPM progression, loudness step, and
//! skip-steering penalties so transitions feel intentional without adding any
//! external dependencies or touching the audio path.

use crate::distance::{distance, nearness_from_distance, FeatureStats};
use crate::SoundVec;

/// Desired energy and tempo trajectory for a listening session.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Arc {
    /// Hold steady energy and tempo.
    #[default]
    Cruise,
    /// Climb gradually in tempo/energy.
    Build,
    /// Ease gently downward in tempo/energy.
    WindDown,
    /// Loosen similarity constraints to encourage more novelty.
    Wander,
}

/// Optional track metadata used to score harmonic, tempo, and loudness flow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DjMeta {
    /// Camelot wheel position: number in `1..=12`, `true` for major (`B`), `false` for minor (`A`).
    pub camelot: Option<(u8, bool)>,
    /// Tempo in beats per minute.
    pub bpm: Option<f32>,
    /// Integrated loudness in LUFS.
    pub lufs: Option<f32>,
}

/// Combined transition score on a `0..=1000` scale with a human-readable summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DjScore {
    pub total: u16,
    pub reason: String,
}

/// Constraints and mood profile for selecting the next track from a candidate pool.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub arc: Arc,
    pub min_bpm: Option<f32>,
    pub max_bpm: Option<f32>,
    /// `0.0` favors close matches; `1.0` rewards greater acoustic contrast.
    pub novelty: f32,
}

impl Recipe {
    pub fn new(name: impl Into<String>, arc: Arc) -> Self {
        Self {
            name: name.into(),
            arc,
            min_bpm: None,
            max_bpm: None,
            novelty: 0.0,
        }
    }

    pub fn with_bpm_range(mut self, min_bpm: f32, max_bpm: f32) -> Self {
        self.min_bpm = Some(min_bpm);
        self.max_bpm = Some(max_bpm);
        self
    }

    pub fn with_novelty(mut self, novelty: f32) -> Self {
        self.novelty = novelty.clamp(0.0, 1.0);
        self
    }

    /// Returns `true` when `bpm` satisfies any configured min/max bounds.
    /// Untapped tracks (`None`) are allowed so partial metadata does not hide tracks.
    pub fn allows_bpm(&self, bpm: Option<f32>) -> bool {
        let Some(b) = bpm.filter(|v| v.is_finite() && *v > 0.0) else {
            return true;
        };
        if let Some(min) = self.min_bpm {
            if b < min {
                return false;
            }
        }
        if let Some(max) = self.max_bpm {
            if b > max {
                return false;
            }
        }
        true
    }
}

/// Borrowed candidate track passed into [`pick_next`].
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub id: i64,
    pub vec: &'a SoundVec,
    pub meta: &'a DjMeta,
}

/// Scores harmonic compatibility between two Camelot wheel positions (`1..=12`, `true = B / major`).
///
/// - Exact match: `1.0`
/// - Relative major/minor or ±1 wheel step (same mode): `0.85`
/// - ±2 wheel steps (same mode): `0.55`
/// - Opposite side of the wheel: `0.2`
pub fn camelot_score(from: (u8, bool), to: (u8, bool)) -> f32 {
    if !is_valid_camelot(from) || !is_valid_camelot(to) {
        return 0.5;
    }
    let diff = (from.0 as i8 - to.0 as i8).abs();
    let dist = diff.min(12 - diff);
    if from.1 == to.1 {
        match dist {
            0 => 1.0,
            1 => 0.85,
            2 => 0.55,
            3 => 0.4,
            4 => 0.3,
            5 => 0.25,
            _ => 0.2,
        }
    } else {
        match dist {
            0 => 0.85,
            1 => 0.5,
            2 => 0.35,
            6 => 0.2,
            _ => 0.25,
        }
    }
}

/// Computes the signed octave-aware BPM delta (`folded_to - from`).
///
/// Tests half-time, unity, and double-time so e.g. `120 → 62` yields `+4.0`.
pub fn octave_bpm_delta(from: f32, to: f32) -> f32 {
    let candidates = [to * 0.5, to, to * 2.0];
    let mut best = to - from;
    for adj in candidates {
        let d = adj - from;
        if d.abs() < best.abs() {
            best = d;
        }
    }
    best
}

/// Scores an octave-aware BPM transition for the requested [`Arc`].
pub fn bpm_score(from: f32, to: f32, arc: Arc) -> f32 {
    if !from.is_finite() || !to.is_finite() || from <= 0.0 || to <= 0.0 {
        return 0.5;
    }
    let delta = octave_bpm_delta(from, to);
    match arc {
        Arc::Cruise => gaussian(delta, 8.0),
        Arc::Build => {
            let d = delta - 4.0;
            let width = if d >= 0.0 { 8.0 } else { 5.0 };
            gaussian(d, width)
        }
        Arc::WindDown => {
            let d = delta + 4.0;
            let width = if d <= 0.0 { 8.0 } else { 5.0 };
            gaussian(d, width)
        }
        Arc::Wander => gaussian(delta, 20.0),
    }
}

/// Scores a loudness jump in LUFS (smaller jumps score higher).
pub fn lufs_score(from: f32, to: f32) -> f32 {
    if !from.is_finite() || !to.is_finite() {
        return 0.5;
    }
    gaussian(to - from, 6.0)
}

/// Scores a transition from `(from_vec, from_meta)` to `(to_vec, to_meta)` for `arc`.
///
/// Any vectors in `avoid_vecs` (for example, recently skipped tracks) demote
/// candidates that sound close to them.
pub fn score_transition(
    from_vec: &SoundVec,
    from_meta: &DjMeta,
    to_vec: &SoundVec,
    to_meta: &DjMeta,
    arc: Arc,
    avoid_vecs: &[&SoundVec],
) -> DjScore {
    let stats = FeatureStats::default();
    score_transition_with_stats(from_vec, from_meta, to_vec, to_meta, arc, avoid_vecs, &stats)
}

fn score_transition_with_stats(
    from_vec: &SoundVec,
    from_meta: &DjMeta,
    to_vec: &SoundVec,
    to_meta: &DjMeta,
    arc: Arc,
    avoid_vecs: &[&SoundVec],
    stats: &FeatureStats,
) -> DjScore {
    let sound_near = sound_similarity(from_vec, to_vec, stats);

    let key = match (from_meta.camelot, to_meta.camelot) {
        (Some(f), Some(t)) => camelot_score(f, t),
        _ => 0.5,
    };
    let tempo = match (from_meta.bpm, to_meta.bpm) {
        (Some(f), Some(t)) => bpm_score(f, t, arc),
        _ => 0.5,
    };
    let loudness = match (from_meta.lufs, to_meta.lufs) {
        (Some(f), Some(t)) => lufs_score(f, t),
        _ => 0.5,
    };

    let (w_sound, w_key, w_bpm, w_lufs) = match arc {
        Arc::Wander => (0.25, 0.25, 0.30, 0.20),
        Arc::Cruise | Arc::Build | Arc::WindDown => (0.40, 0.25, 0.25, 0.10),
    };
    let base = w_sound * sound_near + w_key * key + w_bpm * tempo + w_lufs * loudness;

    let max_avoid_sim = avoid_vecs
        .iter()
        .map(|avoid| sound_similarity(to_vec, avoid, stats))
        .fold(0.0f32, f32::max);
    let total_f = base * (1.0 - 0.55 * max_avoid_sim);
    let total = (total_f * 1000.0).round().clamp(0.0, 1000.0) as u16;

    let reason = format_reason(sound_near, from_meta, to_meta, max_avoid_sim);
    DjScore { total, reason }
}

/// Selects the highest-scoring candidate from `candidates` that satisfies `recipe`
/// and is neither `from_id` nor in `recent_ids`.
pub fn pick_next(
    from_id: i64,
    from_vec: &SoundVec,
    from_meta: &DjMeta,
    candidates: &[Candidate<'_>],
    recipe: &Recipe,
    recent_ids: &[i64],
    avoid_vecs: &[&SoundVec],
) -> Option<(i64, DjScore)> {
    let mut stat_entries = Vec::with_capacity(candidates.len() + 1);
    stat_entries.push((from_id, *from_vec));
    for cand in candidates {
        stat_entries.push((cand.id, *cand.vec));
    }
    let stats = FeatureStats::from_entries(&stat_entries);
    let novelty = recipe.novelty.clamp(0.0, 1.0);
    let mut best: Option<(i64, DjScore)> = None;

    for cand in candidates {
        if cand.id == from_id || recent_ids.contains(&cand.id) {
            continue;
        }
        if !recipe.allows_bpm(cand.meta.bpm) {
            continue;
        }
        let mut score = score_transition_with_stats(from_vec, from_meta, cand.vec, cand.meta, recipe.arc, avoid_vecs, &stats);
        if novelty > 0.0 {
            let sound_near = sound_similarity(from_vec, cand.vec, &stats);
            let contrast_bonus = novelty * (1.0 - sound_near) * 250.0;
            let adjusted = (score.total as f32 * (1.0 - 0.25 * novelty) + contrast_bonus)
                .round()
                .clamp(0.0, 1000.0) as u16;
            score.total = adjusted;
        }

        let replace = match &best {
            None => true,
            Some((best_id, best_score)) => {
                score.total > best_score.total || (score.total == best_score.total && cand.id < *best_id)
            }
        };
        if replace {
            best = Some((cand.id, score));
        }
    }

    best
}

fn sound_similarity(a: &SoundVec, b: &SoundVec, stats: &FeatureStats) -> f32 {
    nearness_from_distance(distance(a, b, stats)) as f32 / 1000.0
}

fn gaussian(delta: f32, width: f32) -> f32 {
    let x = delta / width;
    (-(x * x)).exp().clamp(0.0, 1.0)
}

fn is_valid_camelot(key: (u8, bool)) -> bool {
    (1..=12).contains(&key.0)
}

fn format_camelot(key: (u8, bool)) -> String {
    let letter = if key.1 { 'B' } else { 'A' };
    format!("{}{letter}", key.0)
}

fn format_reason(sound_near: f32, from_meta: &DjMeta, to_meta: &DjMeta, max_avoid_sim: f32) -> String {
    let mut parts = Vec::with_capacity(5);
    parts.push(sound_label(sound_near).to_owned());

    if let (Some(f), Some(t)) = (from_meta.bpm, to_meta.bpm) {
        if f.is_finite() && t.is_finite() && f > 0.0 && t > 0.0 {
            let rounded = octave_bpm_delta(f, t).round() as i32;
            let bpm_part = match rounded {
                0 => "Same BPM".to_owned(),
                d if d > 0 => format!("+{d} BPM"),
                d => format!("{d} BPM"),
            };
            parts.push(bpm_part);
        }
    }

    if let (Some(f), Some(t)) = (from_meta.camelot, to_meta.camelot) {
        if is_valid_camelot(f) && is_valid_camelot(t) {
            parts.push(format!("{}→{}", format_camelot(f), format_camelot(t)));
        }
    }

    if let (Some(f), Some(t)) = (from_meta.lufs, to_meta.lufs) {
        if f.is_finite() && t.is_finite() && (t - f).abs() >= 1.0 {
            parts.push(format!("{:+.0} LUFS", t - f));
        }
    }

    if max_avoid_sim >= 0.7 {
        parts.push("Near skipped".to_owned());
    }

    parts.join(" · ")
}

fn sound_label(sound_near: f32) -> &'static str {
    if sound_near >= 0.80 {
        "Similar warmth"
    } else if sound_near >= 0.55 {
        "Close texture"
    } else if sound_near >= 0.35 {
        "Fresh shift"
    } else {
        "Bold contrast"
    }
}
