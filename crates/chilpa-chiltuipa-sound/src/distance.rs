//! Weighted acoustic distance and `1..=1000` nearness mapping.

use crate::{SoundVec, VECTOR_LEN};
use std::collections::BTreeMap;

/// Maximum number of acoustic neighbours returned per seed.
pub const MAX_NEARNESS_RESULTS: usize = 500;
/// Minimum nearness value kept (drops weak matches to keep the `BTreeMap` compact).
pub const MIN_NEARNESS: u32 = 200;
/// Exponential decay constant mapping combined distance to `1..=1000`.
pub const DEFAULT_EXP_K: f32 = 2.0;

const W_TIMBRE: f32 = 0.45;
const W_SHAPE: f32 = 0.25;
const W_CHROMA: f32 = 0.15;
const W_RHYTHM: f32 = 0.15;
const EPS: f32 = 1e-6;

/// Per-dimension mean and standard deviation for feature standardization.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureStats {
    pub mean: [f32; VECTOR_LEN],
    pub std: [f32; VECTOR_LEN],
}

impl Default for FeatureStats {
    fn default() -> Self {
        Self {
            mean: [0.0; VECTOR_LEN],
            std: [1.0; VECTOR_LEN],
        }
    }
}

impl FeatureStats {
    /// Computes per-dimension mean and std over `entries`.
    /// Falls back to unit variance when fewer than 2 vectors exist or a dimension is constant.
    pub fn from_entries(entries: &[(i64, SoundVec)]) -> Self {
        if entries.len() < 2 {
            return Self::default();
        }
        let mut mean = [0.0f64; VECTOR_LEN];
        let mut m2 = [0.0f64; VECTOR_LEN];
        let mut n = 0.0f64;
        for (_, vec) in entries {
            n += 1.0;
            for (i, &x) in vec.0.iter().enumerate() {
                let xd = x as f64;
                let delta = xd - mean[i];
                mean[i] += delta / n;
                let delta2 = xd - mean[i];
                m2[i] += delta * delta2;
            }
        }
        let mut out_mean = [0.0f32; VECTOR_LEN];
        let mut out_std = [1.0f32; VECTOR_LEN];
        for i in 0..VECTOR_LEN {
            out_mean[i] = mean[i] as f32;
            let s = (m2[i] / n).max(0.0).sqrt() as f32;
            out_std[i] = if s > EPS { s } else { 1.0 };
        }
        Self { mean: out_mean, std: out_std }
    }

    #[inline]
    fn norm(&self, vec: &SoundVec, i: usize) -> f32 {
        (vec.0[i] - self.mean[i]) / self.std[i]
    }
}

/// Computes the weighted acoustic distance between `seed` and `cand`.
///
/// Groups match the #312 design:
/// - `0.45` timbre (cosine distance on standardized MFCC means+stds `0..20`)
/// - `0.25` spectral shape & contrast (RMS L2 on standardized `20..32`)
/// - `0.15` chroma (min cosine distance over semitone shifts `-1, 0, +1` on `32..44`)
/// - `0.15` rhythm & dynamics (octave-tolerant BPM log distance + onset/crest L2 on `44..48`)
pub fn distance(seed: &SoundVec, cand: &SoundVec, stats: &FeatureStats) -> f32 {
    // 1. Timbre (0..20): cosine distance on standardized MFCC features
    let mut dot = 0.0f32;
    let mut ns = 0.0f32;
    let mut nc = 0.0f32;
    for i in 0..20 {
        let a = stats.norm(seed, i);
        let b = stats.norm(cand, i);
        dot += a * b;
        ns += a * a;
        nc += b * b;
    }
    let d_timbre = cosine_distance_from_parts(dot, ns, nc);

    // 2. Spectral shape + contrast (20..32): RMS L2 distance
    let mut shape_sq = 0.0f32;
    for i in 20..32 {
        let diff = stats.norm(seed, i) - stats.norm(cand, i);
        shape_sq += diff * diff;
    }
    let d_shape = (shape_sq / 12.0).sqrt();

    // 3. Chroma (32..44): min cosine distance over shifts {-1, 0, +1}
    let d_chroma = chroma_distance(&seed.0[32..44], &cand.0[32..44]);

    // 4. Rhythm & dynamics (44..48)
    let bpm_s = seed.0[44];
    let bpm_c = cand.0[44];
    let d_bpm = if bpm_s > 0.0 && bpm_c > 0.0 {
        let r0 = (bpm_s / bpm_c).log2().abs();
        let r1 = ((2.0 * bpm_s) / bpm_c).log2().abs();
        let r2 = (bpm_s / (2.0 * bpm_c)).log2().abs();
        r0.min(r1).min(r2)
    } else {
        0.0
    };
    let mut dyn_sq = 0.0f32;
    for i in 45..48 {
        let diff = stats.norm(seed, i) - stats.norm(cand, i);
        dyn_sq += diff * diff;
    }
    let d_dyn = (dyn_sq / 3.0).sqrt();
    let d_rhythm = d_bpm + d_dyn;

    (W_TIMBRE * d_timbre + W_SHAPE * d_shape + W_CHROMA * d_chroma + W_RHYTHM * d_rhythm).max(0.0)
}

/// Maps a non-negative acoustic distance to `1..=1000` (higher = more similar).
pub fn nearness_from_distance(d: f32) -> u32 {
    if !d.is_finite() {
        return 1;
    }
    (1000.0 * (-DEFAULT_EXP_K * d.max(0.0)).exp()).round().clamp(1.0, 1000.0) as u32
}

/// Ranks all indexed tracks against `seed_id` and returns up to [`MAX_NEARNESS_RESULTS`]
/// tracks with nearness `>=` [`MIN_NEARNESS`].
pub fn nearest_for_seed(seed_id: i64, entries: &[(i64, SoundVec)]) -> BTreeMap<i64, u32> {
    let Some((_, seed_vec)) = entries.iter().find(|(id, _)| *id == seed_id) else {
        return BTreeMap::new();
    };
    if entries.len() < 2 {
        return BTreeMap::new();
    }
    let stats = FeatureStats::from_entries(entries);
    let mut scored: Vec<(i64, u32)> = entries
        .iter()
        .filter(|(id, _)| *id != seed_id)
        .filter_map(|(id, vec)| {
            let n = nearness_from_distance(distance(seed_vec, vec, &stats));
            (n >= MIN_NEARNESS).then_some((*id, n))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.truncate(MAX_NEARNESS_RESULTS);
    scored.into_iter().collect()
}

fn cosine_distance_from_parts(dot: f32, norm_a_sq: f32, norm_b_sq: f32) -> f32 {
    let denom = (norm_a_sq * norm_b_sq).sqrt();
    if denom <= EPS {
        return 1.0;
    }
    (1.0 - (dot / denom).clamp(-1.0, 1.0)).clamp(0.0, 2.0)
}

fn chroma_distance(a: &[f32], b: &[f32]) -> f32 {
    let mut norm_a_sq = 0.0f32;
    let mut norm_b_sq = 0.0f32;
    for i in 0..12 {
        norm_a_sq += a[i] * a[i];
        norm_b_sq += b[i] * b[i];
    }
    if norm_a_sq <= EPS && norm_b_sq <= EPS {
        return 0.0;
    }
    let mut best = f32::MAX;
    for shift in [-1isize, 0, 1] {
        let mut dot = 0.0f32;
        for (i, &av) in a.iter().enumerate().take(12) {
            let j = (i as isize + shift).rem_euclid(12) as usize;
            dot += av * b[j];
        }
        let d = cosine_distance_from_parts(dot, norm_a_sq, norm_b_sq);
        if d < best {
            best = d;
        }
    }
    best
}
