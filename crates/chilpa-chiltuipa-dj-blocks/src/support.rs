// SPDX-License-Identifier: MPL-2.0
// Origin: mixless (https://github.com/backrunner/mixless, commit 5896796a49b47b9653c969c724ac32d120c64621), crates/mixless-mixplan/src/{grid.rs,musical.rs,continuity.rs,energy.rs}
// Changes: Collected only the shared helper functions called by rhythm, regime, progression, naturalness and send_fx; removed planner memo caches, vocal-pattern lookups, and SourceGrid/bass_handoff helpers; guarded duplicate beat intervals and non-finite inputs.

//! Shared beat-grid, bar lookup, and level helpers for the MPL-2.0 analysis blocks.

use crate::protocol::{BarFeature, MusicalMoment, TrackAnalysis};

/// Beat timestamps win over the integrated tempo map; the latter also supports
/// partial analyses that have no explicit grid yet.
pub struct Grid<'a>(pub &'a TrackAnalysis);

impl Grid<'_> {
    pub fn meter(&self) -> f32 {
        self.0.tempo.meter_num.max(1) as f32
    }

    pub fn bpm(&self, beat: f32) -> f32 {
        let bpm = self.0.tempo.bpm_at_beat(beat);
        if bpm.is_finite() && bpm > 0.0 {
            bpm.clamp(20.0, 400.0)
        } else {
            120.0
        }
    }

    #[inline]
    pub fn sec(&self, beat: f32) -> f32 {
        let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
        let beats = &self.0.tempo.beats;
        if beats.len() >= 2 {
            let i = (beat.floor() as usize).min(beats.len() - 2);
            return beats[i] + (beat - i as f32) * (beats[i + 1] - beats[i]);
        }
        self.integrate(beat)
    }

    fn integrate(&self, beat: f32) -> f32 {
        let mut pos = 0.0;
        let mut sec = self.0.tempo.downbeats.first().copied().unwrap_or(0.0);
        for segment in &self.0.tempo.segments {
            let start = segment.start_beat.max(pos).min(beat);
            if start > pos {
                sec += (start - pos) * 60.0 / self.bpm(pos);
            }
            pos = start;
            let end = segment.end_beat.min(beat);
            if end > pos {
                sec += (end - pos) * 60.0 / self.bpm(pos);
                pos = end;
            }
            if pos >= beat {
                break;
            }
        }
        sec + (beat - pos) * 60.0 / self.bpm(pos)
    }

    pub fn beat(&self, sec: f32) -> f32 {
        if !sec.is_finite() {
            return 0.0;
        }
        let beats = &self.0.tempo.beats;
        if beats.len() >= 2 {
            let i = beats
                .partition_point(|t| *t <= sec)
                .saturating_sub(1)
                .min(beats.len() - 2);
            let span = (beats[i + 1] - beats[i]).max(1e-4);
            return (i as f32 + (sec - beats[i]) / span).max(0.0);
        }
        let dur = if self.0.duration_sec.is_finite() {
            self.0.duration_sec.max(0.0)
        } else {
            0.0
        };
        let mut lo = 0.0;
        let mut hi = dur * 400.0 / 60.0 + 16.0;
        for _ in 0..32 {
            let mid = (lo + hi) * 0.5;
            if self.sec(mid) < sec {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) * 0.5
    }
}

pub fn feature(track: &TrackAnalysis, sec: f32) -> Option<&BarFeature> {
    let i = track.bars.partition_point(|b| b.end_sec <= sec);
    track.bars.get(i).filter(|b| b.start_sec <= sec)
}

pub fn moment(t: &TrackAnalysis, sec: f32) -> Option<&MusicalMoment> {
    let i = t.moments.partition_point(|m| m.end_sec <= sec);
    t.moments.get(i).filter(|m| m.start_sec <= sec)
}

/// No drum pattern anywhere in the span: every bar lacks both a kick and a
/// hat pulse. Such a side can sound against a beat at an unrelated tempo.
pub fn beatless(t: &TrackAnalysis, start: f32, end: f32) -> bool {
    if let Some(stems) = &t.stems {
        let mut levels: Vec<f32> = stems.frames.iter().map(|f| f.rms[1]).collect();
        let kit = if levels.is_empty() {
            0.0
        } else {
            let idx = (levels.len() - 1) * 4 / 5;
            *levels.select_nth_unstable_by(idx, f32::total_cmp).1
        };
        if kit > 0.001 {
            let first = stems.frames.partition_point(|f| f.end_sec <= start);
            let last = stems.frames.partition_point(|f| f.start_sec < end);
            let span = &stems.frames[first..last.max(first)];
            if !span.is_empty() {
                let bar = ((end - start) / ((end - start) / 2.).ceil().max(1.)).max(0.5);
                let chunk = ((bar / 0.05) as usize).max(1);
                let limit = kit * 0.2;
                return span
                    .chunks(chunk)
                    .all(|c| c.iter().map(|f| f.rms[1]).sum::<f32>() / (c.len() as f32) < limit);
            }
        }
    }
    let mut bars = t
        .bars
        .iter()
        .filter(|bar| bar.end_sec > start + 0.05 && bar.start_sec < end - 0.05)
        .peekable();
    bars.peek().is_some() && bars.all(|bar| bar.kick_salience < 0.3 && bar.hat_salience < 0.5)
}

/// Conservative permission for percussion layering across incompatible keys:
/// one entire overlap must be drum-only evidence, without a pitched foreground.
pub fn percussion_only(t: &TrackAnalysis, start: f32, end: f32) -> bool {
    let mut covered = start;
    for bar in t
        .bars
        .iter()
        .filter(|bar| bar.end_sec > start && bar.start_sec < end)
    {
        if bar.start_sec > covered + 0.01
            || bar.rms <= 0.001
            || bar.vocal_presence > 0.2
            || bar.vocal_confidence.is_some_and(|v| v > 0.25)
            || bar.kick_salience < 0.5
            || bar.onset_density < 0.5
            || bar.chord.is_some()
            || bar.local_key.is_some()
        {
            return false;
        }
        let sum: f32 = bar.chroma.iter().sum();
        let maximum = bar.chroma.iter().copied().fold(0., f32::max);
        if sum <= 0.001 || maximum / sum > 0.14 {
            return false;
        }
        covered = bar.end_sec.min(end);
    }
    covered >= end - 0.01
}

pub fn voice_active(t: &TrackAnalysis, sec: f32) -> f32 {
    if let Some(stems) = &t.stems {
        let i = stems.frames.partition_point(|f| f.end_sec <= sec);
        if let Some(frame) = stems.frames.get(i).filter(|f| f.start_sec <= sec) {
            return frame.vocal_activity;
        }
    }
    moment(t, sec).map_or_else(
        || feature(t, sec).map_or(1., |b| b.vocal_confidence.unwrap_or(b.vocal_presence)),
        |m| {
            if m.rms <= 0.001 {
                0.
            } else {
                m.vocal_confidence.unwrap_or(m.sustain)
            }
        },
    )
}

pub fn energy_reference(t: &TrackAnalysis) -> Option<f32> {
    let mut levels: Vec<_> = t
        .bars
        .iter()
        .map(|b| b.rms)
        .filter(|r| r.is_finite() && *r > 0.001)
        .collect();
    levels.sort_by(f32::total_cmp);
    (!levels.is_empty()).then(|| levels[(levels.len() - 1) * 3 / 4])
}

#[cfg(test)]
pub(crate) fn test_track(
    bpm: f32,
    section: crate::protocol::SectionLabel,
    bars_count: usize,
    kick: f32,
    rms: f32,
) -> TrackAnalysis {
    let bar_sec = 240.0 / bpm;
    let beat_sec = 60.0 / bpm;
    let duration_sec = bars_count as f32 * bar_sec;
    let beats: Vec<f32> = (0..=bars_count * 4).map(|i| i as f32 * beat_sec).collect();
    let downbeats: Vec<f32> = (0..=bars_count).map(|i| i as f32 * bar_sec).collect();
    let bars = (0..bars_count)
        .map(|i| BarFeature {
            bar_index: i as u32,
            start_sec: i as f32 * bar_sec,
            end_sec: (i + 1) as f32 * bar_sec,
            rms,
            crest: 2.0,
            low_db: -12.0,
            mid_db: -14.0,
            high_db: -18.0,
            chroma: [0.0; 12],
            chord: None,
            local_key: None,
            onset_density: if kick > 0.2 { 4.0 } else { 0.4 },
            kick_salience: kick,
            hat_salience: if kick > 0.2 { 0.6 } else { 0.1 },
            vocal_presence: 0.0,
            vocal_confidence: Some(0.0),
            acoustic_live: 0.0,
            ambient_sustained: 0.0,
            energy_slope: 0.0,
            section,
        })
        .collect();
    TrackAnalysis {
        duration_sec,
        tempo: crate::protocol::TempoMap {
            global_bpm: bpm,
            meter_num: 4,
            meter_den: 4,
            segments: vec![crate::protocol::TempoSegment {
                start_beat: 0.0,
                end_beat: (bars_count * 4) as f32,
                bpm,
                confidence: 0.9,
            }],
            beats,
            downbeats,
            pulse_confidence: vec![0.9],
        },
        sections: vec![crate::protocol::Section {
            start_sec: 0.0,
            end_sec: duration_sec,
            label: section,
        }],
        phrase_boundaries: Vec::new(),
        bars,
        moments: Vec::new(),
        stems: None,
        drums_measured: true,
    }
}
