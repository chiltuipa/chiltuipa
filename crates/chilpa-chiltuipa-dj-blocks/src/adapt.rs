// Copyright (c) chiltuipa contributors. MIT licence.

//! Thin translation layer between the DJ data types of this repository
//! (`chilpa-chiltuipa-dj-plan`, `chilpa-chiltuipa-beats`, `chilpa-chiltuipa-voices`)
//! and the standalone MPL-2.0 building blocks in this crate.
//!
//! Missing evidence stays unknown (`None` or empty lists), never invented.

use chilpa_chiltuipa_beats::Found as BeatsFound;
use chilpa_chiltuipa_dj_plan::{
    Beat, Chroma, Mark, Marks, Song, SongNotes, Voice, LEVEL_SECONDS,
};
use chilpa_chiltuipa_voices::Found as VoicesFound;

use crate::naturalness;
use crate::progression;
use crate::protocol::{
    BarFeature, MixPlan, MusicalMoment, PhraseBoundary, Polyline, Section, SectionLabel, TempoMap,
    TempoSegment, TrackAnalysis,
};
use crate::regime::{self, AcousticRegime};
use crate::rhythm;
use crate::structure;

/// Minimum beat certainty accepted when building a beat grid.
const BEAT_SURE: f64 = 0.6;
/// Minimum voice certainty treated as singing.
const VOICE_SUSPECTED: f64 = 0.3;
/// Minimum note certainty accepted when building bar or moment chroma.
const NOTE_LIKELY: f64 = 0.5;
/// Quietest level (LUFS) treated as audible sound.
const SILENT_LUFS: f64 = -60.0;
/// Cap on track duration in seconds so sums stay finite.
const LONGEST_SEC: f64 = 1e7;

fn clean_sec(value: f64, limit: f64) -> Option<f64> {
    (value.is_finite() && value >= 0.0 && value <= limit).then_some(value)
}

fn lufs_to_rms(lufs: f64) -> f32 {
    if !lufs.is_finite() || lufs <= SILENT_LUFS {
        0.0
    } else {
        10.0_f64.powf(lufs.clamp(SILENT_LUFS, 12.0) / 20.0) as f32
    }
}

fn mean_lufs(level: &[f64], from: f64, to: f64) -> Option<f64> {
    if level.is_empty() || !from.is_finite() || !to.is_finite() || to <= from {
        return None;
    }
    let start = ((from / LEVEL_SECONDS).floor().max(0.0) as usize).min(level.len());
    let end = ((to / LEVEL_SECONDS).ceil().max(0.0) as usize).min(level.len());
    let slice = level.get(start..end)?;
    if slice.is_empty() {
        return None;
    }
    let mut sum = 0.0;
    let mut count = 0usize;
    for &v in slice {
        if v.is_finite() {
            sum += v.clamp(SILENT_LUFS, 12.0);
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f64)
}

fn clean_beats(notes: &SongNotes, duration: f64) -> Vec<Beat> {
    let mut beats: Vec<Beat> = notes
        .beats
        .iter()
        .flatten()
        .filter(|b| {
            b.certainty.is_finite()
                && b.certainty >= BEAT_SURE
                && clean_sec(b.time, duration).is_some()
        })
        .copied()
        .collect();
    beats.sort_by(|a, b| a.time.total_cmp(&b.time));
    beats.dedup_by(|later, earlier| later.time - earlier.time < 0.1);
    beats
}

fn median_bpm(beats: &[Beat]) -> Option<f32> {
    let mut intervals: Vec<f64> = beats
        .windows(2)
        .filter_map(|w| {
            let dt = w.get(1)?.time - w.first()?.time;
            (dt.is_finite() && dt > 0.15 && dt < 2.0).then_some(dt)
        })
        .collect();
    if intervals.len() < 4 {
        return None;
    }
    intervals.sort_by(f64::total_cmp);
    let mid = intervals.get(intervals.len() / 2).copied()?;
    let bpm = 60.0 / mid;
    (bpm.is_finite() && (20.0..=400.0).contains(&bpm)).then_some(bpm as f32)
}

fn clean_voices(notes: &SongNotes, duration: f64) -> Option<Vec<(f64, f64, f64)>> {
    let raw = notes.voices.as_ref()?;
    let mut lines: Vec<(f64, f64, f64)> = raw
        .iter()
        .filter_map(|v| {
            let from = clean_sec(v.from, duration)?;
            let to = clean_sec(v.to.min(duration), duration)?;
            if !(v.certainty.is_finite() && v.certainty >= VOICE_SUSPECTED && to > from) {
                return None;
            }
            Some((from, to, v.certainty.clamp(0.0, 1.0)))
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(lines)
}

fn bar_voice(voices: Option<&[(f64, f64, f64)]>, from: f64, to: f64) -> (f32, Option<f32>) {
    let Some(lines) = voices else {
        // Unknown voices keep full overlap risk and no model certainty.
        return (1.0, None);
    };
    let span = (to - from).max(1e-6);
    let mut covered = 0.0;
    let mut conf_sum = 0.0;
    for &(vf, vt, cert) in lines {
        let part = (vt.min(to) - vf.max(from)).max(0.0);
        if part > 0.0 {
            covered += part;
            conf_sum += part * cert;
        }
    }
    let presence = (covered / span).clamp(0.0, 1.0) as f32;
    let confidence = if covered > 0.0 {
        (conf_sum / covered).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    (presence, Some(confidence))
}

fn bar_chroma(chroma: Option<&[Chroma]>, from: f64, to: f64) -> [f32; 12] {
    let Some(slices) = chroma else {
        return [0.0; 12];
    };
    let mut sum = [0.0_f64; 12];
    let mut weight = 0.0;
    for slice in slices {
        if !(slice.certainty.is_finite() && slice.certainty >= NOTE_LIKELY) {
            continue;
        }
        let part = (slice.to.min(to) - slice.from.max(from)).max(0.0);
        if part <= 0.0 || !slice.strength.iter().all(|s| s.is_finite() && *s >= 0.0) {
            continue;
        }
        for (dst, &val) in sum.iter_mut().zip(&slice.strength) {
            *dst += val.clamp(0.0, 1.0) * part;
        }
        weight += part;
    }
    if weight <= 0.0 {
        return [0.0; 12];
    }
    std::array::from_fn(|i| (sum[i] / weight).clamp(0.0, 1.0) as f32)
}

/// Convert outputs of `chilpa-chiltuipa-beats` and `chilpa-chiltuipa-voices`
/// into the shared `SongNotes` structure.
pub fn notes_from_parts(
    beats: Option<&BeatsFound>,
    voices: Option<&VoicesFound>,
    level: Option<&[f64]>,
) -> SongNotes {
    SongNotes {
        loudness: None,
        level: level.map(<[f64]>::to_vec),
        marks: Marks::default(),
        ending: None,
        beats: beats.map(|b| {
            b.beats
                .iter()
                .map(|beat| Beat {
                    time: beat.time,
                    place: beat.place,
                    certainty: beat.certainty,
                })
                .collect()
        }),
        phrases: beats.map(|b| {
            b.phrases
                .iter()
                .map(|p| Mark {
                    time: p.time,
                    certainty: p.certainty,
                })
                .collect()
        }),
        voices: voices.map(|v| {
            v.voices
                .iter()
                .map(|line| Voice {
                    from: line.from,
                    to: line.to,
                    certainty: line.certainty,
                })
                .collect()
        }),
        notes: beats.map(|b| {
            b.notes
                .iter()
                .map(|n| Chroma {
                    from: n.from,
                    to: n.to,
                    strength: n.strength,
                    certainty: 1.0,
                })
                .collect()
        }),
    }
}

/// Build a `TrackAnalysis` directly from a `Song` in `chilpa-chiltuipa-dj-plan`.
pub fn from_song(song: &Song) -> TrackAnalysis {
    from_song_notes(song.length, &song.notes)
}

/// Build a `TrackAnalysis` from a song length in seconds and its `SongNotes`.
/// Fields that were never measured stay empty or zero rather than being invented.
pub fn from_song_notes(duration_sec: f64, notes: &SongNotes) -> TrackAnalysis {
    let duration = if duration_sec.is_finite() {
        duration_sec.clamp(0.0, LONGEST_SEC)
    } else {
        0.0
    };
    let beats = clean_beats(notes, duration);
    let beat_times: Vec<f32> = beats.iter().map(|b| b.time as f32).collect();
    let downbeats: Vec<f32> = beats
        .iter()
        .filter(|b| b.place == 1)
        .map(|b| b.time as f32)
        .collect();
    let meter_num = beats
        .iter()
        .map(|b| b.place)
        .max()
        .filter(|&m| (2..=7).contains(&m))
        .unwrap_or(0);
    let global_bpm = median_bpm(&beats).unwrap_or(0.0);
    let segments = if global_bpm > 0.0 && !beats.is_empty() {
        vec![TempoSegment {
            start_beat: 0.0,
            end_beat: beats.len() as f32,
            bpm: global_bpm,
            confidence: 0.7,
        }]
    } else {
        Vec::new()
    };
    let tempo = TempoMap {
        global_bpm,
        meter_num,
        meter_den: if meter_num > 0 { 4 } else { 0 },
        pulse_confidence: segments.iter().map(|s| s.confidence).collect(),
        segments,
        beats: beat_times,
        downbeats: downbeats.clone(),
    };

    let voices = clean_voices(notes, duration);
    let level = notes.level.as_deref();
    let chroma = notes.notes.as_deref();
    let mut bars = Vec::new();
    for (idx, pair) in downbeats.windows(2).enumerate() {
        let Some(&start) = pair.first() else { continue };
        let Some(&end) = pair.get(1) else { continue };
        if end <= start {
            continue;
        }
        let lufs = level.and_then(|l| mean_lufs(l, f64::from(start), f64::from(end)));
        let rms = lufs.map_or(0.0, lufs_to_rms);
        let db = lufs.map_or(-120.0, |v| v.clamp(-120.0, 12.0) as f32);
        let (vocal_presence, vocal_confidence) =
            bar_voice(voices.as_deref(), f64::from(start), f64::from(end));
        bars.push(BarFeature {
            bar_index: idx as u32,
            start_sec: start,
            end_sec: end,
            rms,
            low_db: db,
            mid_db: db,
            high_db: db,
            chroma: bar_chroma(chroma, f64::from(start), f64::from(end)),
            vocal_presence,
            vocal_confidence,
            section: SectionLabel::Unknown,
            ..BarFeature::default()
        });
    }

    let mut moments = Vec::new();
    if let Some(slices) = chroma {
        for slice in slices {
            let Some(from) = clean_sec(slice.from, duration) else { continue };
            let Some(to) = clean_sec(slice.to.min(duration), duration) else { continue };
            if !(to > from
                && slice.certainty.is_finite()
                && slice.certainty >= NOTE_LIKELY
                && slice.strength.iter().all(|s| s.is_finite() && *s >= 0.0))
            {
                continue;
            }
            let lufs = level.and_then(|l| mean_lufs(l, from, to));
            let rms = lufs.map_or(0.0, lufs_to_rms);
            let db = lufs.map_or(-120.0, |v| v.clamp(-120.0, 12.0) as f32);
            let (_, vocal_conf) = bar_voice(voices.as_deref(), from, to);
            moments.push(MusicalMoment {
                start_sec: from as f32,
                end_sec: to as f32,
                rms,
                band_db: [db; 3],
                chroma: std::array::from_fn(|i| slice.strength[i].clamp(0.0, 1.0) as f32),
                onset: 0.0,
                attack_sec: 0.0,
                low_onset: 0.0,
                sustain: slice.certainty.clamp(0.0, 1.0) as f32,
                pitch_midi: None,
                vocal_confidence: vocal_conf,
            });
        }
        moments.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    }

    TrackAnalysis {
        duration_sec: duration as f32,
        tempo,
        sections: Vec::new(),
        phrase_boundaries: Vec::new(),
        bars,
        moments,
        stems: None,
        // SongNotes carries no kick, hat, onset, acoustic or ambient measurements.
        drums_measured: false,
    }
}

fn has_measured_drums(t: &TrackAnalysis, r: (f32, f32)) -> bool {
    t.drums_measured
        || t.stems.as_ref().is_some_and(|s| {
            s.frames
                .iter()
                .any(|f| f.end_sec > r.0 && f.start_sec < r.1 && f.rms[1] > 0.001)
        })
}

fn has_bars_in(t: &TrackAnalysis, r: (f32, f32)) -> bool {
    r.0.is_finite()
        && r.1.is_finite()
        && r.1 > r.0
        && t.bars.iter().any(|bar| bar.end_sec > r.0 && bar.start_sec < r.1)
}

/// Detect sections and phrase boundaries, returning `None` when the analysis
/// has no audible bars (empty, very short, or silent).
pub fn sections_of(analysis: &mut TrackAnalysis) -> Option<(Vec<Section>, Vec<PhraseBoundary>)> {
    if analysis.bars.is_empty() || analysis.bars.iter().all(|b| !b.rms.is_finite() || b.rms <= 0.001) {
        return None;
    }
    let (sections, phrases) = structure::detect(&mut analysis.bars, &analysis.tempo.downbeats);
    analysis.sections = sections.clone();
    analysis.phrase_boundaries = phrases.clone();
    Some((sections, phrases))
}

/// Classify a pair of windows into quantized, live/elastic, or beatless flow.
/// Returns `None` when either window lacks bars or measured drum evidence.
pub fn regime_of(
    a: &TrackAnalysis,
    ra: (f32, f32),
    b: &TrackAnalysis,
    rb: (f32, f32),
) -> Option<AcousticRegime> {
    if !has_bars_in(a, ra)
        || !has_bars_in(b, rb)
        || !has_measured_drums(a, ra)
        || !has_measured_drums(b, rb)
    {
        return None;
    }
    Some(regime::classify_pair(a, ra, b, rb))
}

/// Compare the rhythmic groove of two windows, returning `None` when either
/// side lacks beat or onset evidence.
pub fn groove_of(
    a: &TrackAnalysis,
    ra: (f32, f32),
    b: &TrackAnalysis,
    rb: (f32, f32),
) -> Option<f32> {
    rhythm::groove_compatibility_opt(a, b, ra, rb)
}

/// Measure harmonic tension over an aligned overlap, returning `None` when
/// pitched note evidence is insufficient.
pub fn tension_of(
    a: &TrackAnalysis,
    b: &TrackAnalysis,
    sa: &Polyline,
    sb: &Polyline,
    length_bars: f32,
    shift_a: f32,
    shift_b: f32,
) -> Option<f32> {
    if !length_bars.is_finite() || length_bars <= 0.0 {
        return None;
    }
    progression::tension_opt(a, b, sa, sb, length_bars, shift_a, shift_b)
}

/// Evaluate transition naturalness, returning `None` when the plan has no
/// summary, either track has no bars, or either transition window lacks
/// measured drum evidence.
pub fn naturalness_of(plan: &MixPlan, a: &TrackAnalysis, b: &TrackAnalysis) -> Option<(f32, f32)> {
    if plan.summary.is_none() || a.bars.is_empty() || b.bars.is_empty() {
        return None;
    }
    let ra = (plan.t_in_a, plan.t_out_a.max(plan.t_in_a + 0.1));
    let rb = (plan.t_in_b, plan.t_end_b.max(plan.t_in_b + 0.1));
    if !ra.0.is_finite()
        || !ra.1.is_finite()
        || !rb.0.is_finite()
        || !rb.1.is_finite()
        || !has_measured_drums(a, ra)
        || !has_measured_drums(b, rb)
    {
        return None;
    }
    Some(naturalness::evaluate(plan, a, b))
}

fn should_replace_mark(existing: Option<Mark>, candidate: Option<Mark>) -> bool {
    let Some(new) = candidate else {
        return false;
    };
    if !new.certainty.is_finite() {
        return false;
    }
    match existing {
        None => true,
        Some(old) => !old.certainty.is_finite() || new.certainty > old.certainty,
    }
}

/// Turn detected sections into `Marks` for `SongNotes`.
///
/// `first_sound` and `last_sound` are left `None` because bars span only the
/// downbeats; beatless intros, endings and partial beat runs would otherwise
/// override the true audible bounds read from `level`.
pub fn sections_to_marks(sections: &[Section]) -> Marks {
    let intro_end = sections
        .iter()
        .take_while(|s| matches!(s.label, SectionLabel::Silence | SectionLabel::Intro))
        .filter(|s| s.label == SectionLabel::Intro)
        .last()
        .map(|s| Mark {
            time: f64::from(s.end_sec),
            certainty: 0.65,
        });
    let outro_start = sections
        .iter()
        .rev()
        .take_while(|s| matches!(s.label, SectionLabel::Silence | SectionLabel::Outro))
        .filter(|s| s.label == SectionLabel::Outro)
        .last()
        .map(|s| Mark {
            time: f64::from(s.start_sec),
            certainty: 0.65,
        });
    Marks {
        first_sound: None,
        intro_end,
        outro_start,
        last_sound: None,
    }
}

/// Write detected `intro_end`, `outro_start` and phrase boundaries back into
/// `SongNotes`.
///
/// `first_sound` and `last_sound` are not written because bars span only the
/// downbeats; keep existing marks or let `dj-plan` read them from `level`.
/// Existing `intro_end` and `outro_start` marks are replaced only when the new
/// mark has strictly higher certainty. Existing non-empty `phrases` are kept so
/// measured phrases (for example from `chilpa-chiltuipa-beats`) are not
/// replaced by boundaries that include plain 8-bar steps.
pub fn apply_structure(notes: &mut SongNotes, sections: &[Section], phrases: &[PhraseBoundary]) {
    let marks = sections_to_marks(sections);
    if should_replace_mark(notes.marks.intro_end, marks.intro_end) {
        notes.marks.intro_end = marks.intro_end;
    }
    if should_replace_mark(notes.marks.outro_start, marks.outro_start) {
        notes.marks.outro_start = marks.outro_start;
    }
    if !phrases.is_empty() && notes.phrases.as_ref().is_none_or(Vec::is_empty) {
        let mut out: Vec<Mark> = phrases
            .iter()
            .filter(|p| p.time_sec.is_finite() && p.time_sec >= 0.0 && p.confidence.is_finite())
            .map(|p| Mark {
                time: f64::from(p.time_sec),
                certainty: f64::from(p.confidence.clamp(0.0, 1.0)),
            })
            .collect();
        out.sort_by(|a, b| a.time.total_cmp(&b.time));
        out.dedup_by(|later, earlier| (later.time - earlier.time).abs() < 0.05);
        if !out.is_empty() {
            notes.phrases = Some(out);
        }
    }
}
