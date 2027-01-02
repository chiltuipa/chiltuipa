//! Beat-grid adapter accepting `chilpa-chiltuipa-beats::Beat` slices (including drifting tempos,
//! doubtful beats, or no beats at all) while keeping ClubCraft's `BeatGrid` interface.
//!
//! ClubCraft assumes a single constant-BPM `BeatGrid`. For dance music that is accurate; for rock
//! with a live drummer, ballads, or stretches where no steady beat was found, this module builds
//! a piecewise-linear timeline through the actual beat times and falls back to fixed 2-second
//! stretches (`0.125` s per 16th-note step) when beats are missing or too uncertain.

use chilpa_chiltuipa_beats::Beat;

/// Minimum beat certainty for a beat to be used (matches `chilpa_chiltuipa_beats::CERTAIN_LEAST`).
pub const BEAT_CERTAINTY_MIN: f64 = 0.1;
/// Minimum mean certainty required before trusting the detected beat grid over fixed stretches.
pub const GRID_CERTAINTY_MIN: f64 = 0.25;
/// Minimum usable beats required to form a tempo grid.
pub const MIN_BEATS: usize = 2;
/// Fallback tempo (BPM) used when no confident beat grid is available (gives 2.0 s per 4-beat bar).
pub const FALLBACK_BPM: f64 = 120.0;
/// Maximum tempo drift (coefficient of variation of beat intervals) considered "steady".
pub const STEADY_CV_MAX: f64 = 0.04;

/// A constant-tempo beat grid (matches ClubCraft `clubcraft_core::BeatGrid`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    pub bpm: f64,
    /// Time (s) of the grid anchor (bar 0, beat 0).
    pub downbeat: f64,
    pub beats_per_bar: u32,
}

impl BeatGrid {
    pub fn new(bpm: f64, downbeat: f64) -> Self {
        let bpm = if bpm.is_finite() && bpm > 10.0 && bpm < 400.0 { bpm } else { FALLBACK_BPM };
        let downbeat = if downbeat.is_finite() { downbeat } else { 0.0 };
        BeatGrid { bpm, downbeat, beats_per_bar: 4 }
    }

    pub fn beat_len(&self) -> f64 {
        let bpm = if self.bpm.is_finite() && self.bpm > 10.0 && self.bpm < 400.0 {
            self.bpm
        } else {
            FALLBACK_BPM
        };
        60.0 / bpm
    }

    pub fn bar_len(&self) -> f64 {
        self.beat_len() * self.beats_per_bar.max(1) as f64
    }

    /// Fractional beat index at time `t`.
    pub fn beat_at(&self, t: f64) -> f64 {
        (t - self.downbeat) / self.beat_len()
    }

    pub fn time_of_beat(&self, beat: f64) -> f64 {
        self.downbeat + beat * self.beat_len()
    }

    /// Fractional bar index at time `t`.
    pub fn bar_at(&self, t: f64) -> f64 {
        self.beat_at(t) / self.beats_per_bar.max(1) as f64
    }

    pub fn time_of_bar(&self, bar: f64) -> f64 {
        self.time_of_beat(bar * self.beats_per_bar.max(1) as f64)
    }

    /// Snap `t` to the nearest multiple of `beats` (e.g. 1.0 = beat, 0.25 = 16th note, 4.0 = bar).
    pub fn snap(&self, t: f64, beats: f64) -> f64 {
        if !beats.is_finite() || beats <= 0.0 {
            return t;
        }
        let b = self.beat_at(t) / beats;
        self.time_of_beat(b.round() * beats)
    }
}

/// Piecewise-linear beat timeline built from `chilpa-chiltuipa-beats::Beat` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct BeatTrack {
    /// Sorted usable beat times (s), relative to the start of the stretch.
    pub times: Vec<f64>,
    /// Index in `times` corresponding to beat 0 (the anchor downbeat).
    pub anchor_idx: usize,
    /// Constant-tempo approximation matching ClubCraft's `BeatGrid`.
    pub grid: BeatGrid,
    /// True when real, sufficiently certain beats were used; false on fixed 2 s fallback.
    pub has_beats: bool,
    /// Mean certainty of the usable beats (0.0 on fallback).
    pub certainty: f64,
    /// True when the beat-to-beat interval variation is within [`STEADY_CV_MAX`].
    pub steady: bool,
    /// Local beat index of the first bar start if a downbeat (`place == 1`) was seen.
    pub downbeat_certainty: f64,
}

impl BeatTrack {
    /// Builds a [`BeatTrack`] from beats whose `time` is in song time, shifted by `begins_at`.
    pub fn from_beats(beats: &[Beat], begins_at: f64, duration: f64) -> Self {
        let mut usable: Vec<(f64, u8, f64, f64)> = beats
            .iter()
            .filter_map(|b| {
                if !b.time.is_finite() || !b.certainty.is_finite() || b.certainty < BEAT_CERTAINTY_MIN {
                    return None;
                }
                let local = b.time - begins_at;
                if !local.is_finite() || local < -0.5 || local > duration + 0.5 {
                    return None;
                }
                let cert = b.certainty.clamp(0.0, 1.0);
                let pcert = if b.place_certainty.is_finite() {
                    b.place_certainty.clamp(0.0, cert)
                } else {
                    0.0
                };
                Some((local, b.place, cert, pcert))
            })
            .collect();

        usable.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Drop duplicate/near-simultaneous beats (< 80 ms apart), keeping the more certain one.
        let mut dedup: Vec<(f64, u8, f64, f64)> = Vec::with_capacity(usable.len());
        for item in usable {
            if let Some(last) = dedup.last_mut() {
                if (item.0 - last.0).abs() < 0.08 {
                    if item.2 > last.2 {
                        *last = item;
                    }
                    continue;
                }
            }
            dedup.push(item);
        }

        if dedup.len() < MIN_BEATS {
            return Self::fallback();
        }

        let mean_cert = dedup.iter().map(|x| x.2).sum::<f64>() / dedup.len() as f64;
        if mean_cert < GRID_CERTAINTY_MIN {
            return Self::fallback_with_certainty(mean_cert);
        }

        let intervals: Vec<f64> = dedup
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .filter(|&dt| (0.15..=2.5).contains(&dt))
            .collect();
        if intervals.is_empty() {
            return Self::fallback_with_certainty(mean_cert);
        }

        let mut sorted = intervals.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let med_dt = sorted[sorted.len() / 2];
        let bpm = (60.0 / med_dt).clamp(30.0, 300.0);

        // Ignore isolated dropped-beat gaps (e.g. 2x med_dt) when judging steadiness so a
        // steady drum machine with a few skipped beats is not mislabelled as a drifting drummer.
        let inliers: Vec<f64> = intervals
            .iter()
            .copied()
            .filter(|&dt| dt >= 0.65 * med_dt && dt <= 1.35 * med_dt)
            .collect();
        let inlier_share = inliers.len() as f64 / intervals.len() as f64;
        let cv = if inliers.len() >= 2 {
            let mean_dt = inliers.iter().sum::<f64>() / inliers.len() as f64;
            let var_dt = inliers.iter().map(|dt| (dt - mean_dt).powi(2)).sum::<f64>() / inliers.len() as f64;
            if mean_dt > 0.0 { var_dt.sqrt() / mean_dt } else { 1.0 }
        } else {
            1.0
        };
        let steady = inlier_share >= 0.75 && cv <= STEADY_CV_MAX;

        // Infer beats per bar from confident downbeat spacing (default 4).
        let downbeats: Vec<usize> = dedup
            .iter()
            .enumerate()
            .filter(|(_, x)| x.1 == 1 && x.3 >= BEAT_CERTAINTY_MIN)
            .map(|(i, _)| i)
            .collect();
        let beats_per_bar = infer_beats_per_bar(&downbeats, &dedup);
        let (anchor_idx, downbeat_certainty) = downbeats
            .first()
            .map(|&i| (i, dedup[i].3))
            .unwrap_or((0, 0.0));
        let times: Vec<f64> = dedup.iter().map(|x| x.0).collect();
        let downbeat = times.get(anchor_idx).copied().unwrap_or(0.0);

        Self {
            times,
            anchor_idx,
            grid: BeatGrid { bpm, downbeat, beats_per_bar },
            has_beats: true,
            certainty: mean_cert,
            steady,
            downbeat_certainty,
        }
    }

    /// Fixed 2-second-bar fallback when no beats are provided.
    pub fn fallback() -> Self {
        Self::fallback_with_certainty(0.0)
    }

    fn fallback_with_certainty(certainty: f64) -> Self {
        Self {
            times: Vec::new(),
            anchor_idx: 0,
            grid: BeatGrid::new(FALLBACK_BPM, 0.0),
            has_beats: false,
            certainty: certainty.clamp(0.0, 1.0),
            steady: false,
            downbeat_certainty: 0.0,
        }
    }

    /// Fractional beat index at local time `t` (follows actual beats when available).
    pub fn beat_at(&self, t: f64) -> f64 {
        if !self.has_beats || self.times.len() < 2 {
            return self.grid.beat_at(t);
        }
        let anchor = self.anchor_idx as f64;
        let bl = self.grid.beat_len();
        let first = self.times[0];
        if t <= first {
            return (t - first) / bl - anchor;
        }
        let last_i = self.times.len() - 1;
        let last = self.times[last_i];
        if t >= last {
            return (last_i as f64 - anchor) + (t - last) / bl;
        }
        // Binary search for segment [i, i + 1] containing t.
        let pos = self.times.partition_point(|&bt| bt <= t);
        let i = pos.saturating_sub(1).min(last_i.saturating_sub(1));
        let t0 = self.times[i];
        let t1 = self.times[i + 1];
        let span = t1 - t0;
        let frac = if span > 1e-6 { ((t - t0) / span).clamp(0.0, 1.0) } else { 0.0 };
        (i as f64 + frac) - anchor
    }

    /// Local time (s) for fractional beat index `beat` (follows actual beats when available).
    pub fn time_of_beat(&self, beat: f64) -> f64 {
        if !self.has_beats || self.times.len() < 2 {
            return self.grid.time_of_beat(beat);
        }
        let pos = beat + self.anchor_idx as f64;
        let bl = self.grid.beat_len();
        if pos <= 0.0 {
            return self.times[0] + pos * bl;
        }
        let last_i = self.times.len() - 1;
        if pos >= last_i as f64 {
            return self.times[last_i] + (pos - last_i as f64) * bl;
        }
        let i = (pos.floor() as usize).min(last_i.saturating_sub(1));
        let frac = (pos - i as f64).clamp(0.0, 1.0);
        self.times[i] + frac * (self.times[i + 1] - self.times[i])
    }

    /// Fractional bar index at local time `t`.
    pub fn bar_at(&self, t: f64) -> f64 {
        self.beat_at(t) / self.grid.beats_per_bar.max(1) as f64
    }

    /// Local time (s) for bar index `bar`.
    pub fn time_of_bar(&self, bar: f64) -> f64 {
        self.time_of_beat(bar * self.grid.beats_per_bar.max(1) as f64)
    }

    /// Tempo (BPM) if real beats were used, otherwise `None`.
    pub fn bpm(&self) -> Option<f64> {
        self.has_beats.then_some(self.grid.bpm)
    }

    /// Snaps `t` to the nearest beat or bar inside `[lo, hi]`, if one lies inside the range.
    pub fn snap_in_range(&self, lo: f64, hi: f64, beats_step: f64) -> Option<f64> {
        if !self.has_beats || !lo.is_finite() || !hi.is_finite() || hi < lo || beats_step <= 0.0 {
            return None;
        }
        let b0 = (self.beat_at(lo) / beats_step).ceil();
        let b1 = (self.beat_at(hi) / beats_step).floor();
        if b0 > b1 {
            return None;
        }
        let mid = 0.5 * (lo + hi);
        let mut best: Option<f64> = None;
        let mut k = b0;
        let mut guard = 0usize;
        while k <= b1 && guard < 128 {
            let t = self.time_of_beat(k * beats_step);
            if t >= lo && t <= hi
                && best.is_none_or(|b| (t - mid).abs() < (b - mid).abs())
            {
                best = Some(t);
            }
            k += 1.0;
            guard += 1;
        }
        best
    }
}

fn infer_beats_per_bar(downbeats: &[usize], dedup: &[(f64, u8, f64, f64)]) -> u32 {
    if downbeats.len() >= 2 {
        let mut diffs: Vec<usize> = downbeats
            .windows(2)
            .map(|w| w[1].saturating_sub(w[0]))
            .filter(|&d| (2..=8).contains(&d))
            .collect();
        if !diffs.is_empty() {
            diffs.sort_unstable();
            return diffs[diffs.len() / 2] as u32;
        }
    }
    let max_place = dedup.iter().map(|x| x.1).max().unwrap_or(0);
    if (2..=8).contains(&max_place) {
        u32::from(max_place)
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(time: f64, place: u8, cert: f64) -> Beat {
        Beat { time, place, certainty: cert, place_certainty: cert * 0.9, stretch_certainty: 0.0 }
    }

    #[test]
    fn drifting_live_beats_follow_actual_times() {
        // Tempo speeds up from ~100 BPM (0.6 s) to ~120 BPM (0.5 s).
        let times = [0.0, 0.6, 1.18, 1.74, 2.28, 2.8, 3.3, 3.8, 4.3];
        let beats: Vec<Beat> = times
            .iter()
            .enumerate()
            .map(|(i, &t)| beat(t, (i % 4 + 1) as u8, 0.7))
            .collect();
        let bt = BeatTrack::from_beats(&beats, 0.0, 5.0);
        assert!(bt.has_beats);
        assert!(!bt.steady);
        assert_eq!(bt.grid.beats_per_bar, 4);
        assert!((bt.time_of_beat(4.0) - 2.28).abs() < 1e-9);
        assert!((bt.beat_at(2.28) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn missing_or_doubtful_beats_fall_back() {
        let empty = BeatTrack::from_beats(&[], 0.0, 10.0);
        assert!(!empty.has_beats);
        assert!(empty.bpm().is_none());

        let doubtful: Vec<Beat> = (0..16).map(|i| beat(i as f64 * 0.5, 1, 0.15)).collect();
        let bt = BeatTrack::from_beats(&doubtful, 0.0, 10.0);
        assert!(!bt.has_beats);
        assert!((bt.certainty - 0.15).abs() < 1e-9);
    }

    #[test]
    fn skipped_beats_do_not_mark_steady_tempo_as_drifting() {
        // Steady 120 BPM (0.5 s) with beats 6 and 14 dropped (1.0 s gaps).
        let beats: Vec<Beat> = (0..24)
            .filter(|&i| i != 6 && i != 14)
            .map(|i| beat(i as f64 * 0.5, (i % 4 + 1) as u8, 0.7))
            .collect();
        let bt = BeatTrack::from_beats(&beats, 0.0, 12.0);
        assert!(bt.has_beats);
        assert!(bt.steady, "isolated skipped beats should stay steady: {bt:?}");
        assert!((bt.grid.bpm - 120.0).abs() < 0.5);
    }
}
