//! Translates `chilpa_chiltuipa_dj_plan::Song` and `SongNotes` into `mixless_protocol::TrackAnalysis`.
//!
//! Fields that `SongNotes` does not carry stay unknown (empty or `None`), never invented.
//! Every gap or lossy mapping is recorded in [`AnalysisReport::gaps`].
use core::fmt;
use chilpa_chiltuipa_dj_plan::{Beat, Chroma, Song, SongNotes, LEVEL_SECONDS};
use mixless_protocol::{
    estimate_key, BarFeature, PhraseBoundary, Section, SectionLabel, TempoMap, TempoSegment,
    TonalFrame, TrackAnalysis, TrackId,
};

use crate::error::{Error, Result};

/// Beats below this certainty are omitted rather than handed to mixless as fact.
const SURE_BEAT: f64 = 0.6;
/// Marks, phrases, and chroma below this certainty are omitted.
const LIKELY: f64 = 0.5;
/// Voices at or above this certainty count as present (conservative, matches dj-plan).
const SUSPECTED_VOICE: f64 = 0.3;
/// Minimum spacing between consecutive beats in seconds.
const MIN_BEAT_STEP: f64 = 0.05;
/// Adjacent beat intervals within this relative fraction stay in one tempo segment.
const SEGMENT_BPM_TOL: f64 = 0.005;

/// Options supplied by the caller for fields absent from `SongNotes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisOptions {
    /// Source sample rate in Hz; `SongNotes` does not store it.
    pub sample_rate: u32,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        Self { sample_rate: 48_000 }
    }
}

/// Information lost or absent when converting a `Song` into `TrackAnalysis`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gap {
    /// `sample_rate` is not in `SongNotes` and was supplied by the caller.
    SampleRateSupplied,
    /// No sure beat carried a bar position (`place`), so meter 4 was assumed for mixless validation.
    MeterAssumed,
    /// `SongNotes` has no meter denominator; `meter_den` was set to 4 for mixless validation.
    MeterDenominatorAbsent,
    BeatsMissing,
    BeatsTooFew,
    DownbeatsMissing,
    TempoUnmeasured,
    LoudnessUnused,
    EndingUnused,
    AlbumUnused,
    AsIsUnused,
    /// `level` has 0.1 s resolution; mixless only stores per-bar RMS.
    LevelFinerResolutionLost,
    /// `level` is present, but no bar grid exists to attach bar RMS values to.
    LevelWithoutBars,
    /// `SongNotes` does not measure kick salience, hat salience, onset density, or crest.
    KickAndPercussionAbsent,
    /// `SongNotes` has broadband LUFS only, not low/mid/high band dB.
    SpectralBandsUnmeasured,
    /// `SongNotes` has no acoustic/live or ambient/sustained posteriors.
    LiveAndAmbientUnmeasured,
    /// `SongNotes` has no 50 ms spectral moments.
    MomentsAbsent,
    /// `SongNotes` has no stem separation evidence.
    StemsAbsent,
    /// `SongNotes` has no verse/chorus/drop/break labels (only intro/outro/silence marks).
    SectionsUnlabeled,
    /// `SongNotes` phrases carry no timbral novelty score.
    PhraseNoveltyAbsent,
    MixRegionsAbsent,
    /// Per-line voice certainty is collapsed to the max certainty per bar.
    VoiceCertaintyAggregated,
    /// Per-frame chroma certainty is thresholded and dropped (`TonalFrame` has no certainty field).
    ChromaCertaintyDropped,
    /// `voices` was `None`, so bar `vocal_presence` is set to 1.0 (conservative risk) with `vocal_confidence: None`.
    VoicesUnknownMarkedRisky,
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Gap::SampleRateSupplied => "sample_rate is absent from SongNotes and was supplied by the caller",
            Gap::MeterAssumed => "bar length was unknown; meter_num=4 was set because mixless rejects 0",
            Gap::MeterDenominatorAbsent => "meter denominator is absent from SongNotes; meter_den=4 was set",
            Gap::BeatsMissing => "beats were not analysed",
            Gap::BeatsTooFew => "fewer than two sure beats; no tempo map could be derived",
            Gap::DownbeatsMissing => "no sure downbeats (place == 1) were present",
            Gap::TempoUnmeasured => "global tempo could not be measured from beats",
            Gap::LoudnessUnused => "whole-song LUFS loudness has no field in TrackAnalysis",
            Gap::EndingUnused => "EndingKind (Hit/LongChord/Fade/Cut) has no field in TrackAnalysis",
            Gap::AlbumUnused => "album adjacency (Place) has no field in TrackAnalysis",
            Gap::AsIsUnused => "as_is (classical/spoken/live album) has no field in TrackAnalysis",
            Gap::LevelFinerResolutionLost => "0.1 s level curve was aggregated into bar RMS",
            Gap::LevelWithoutBars => "0.1 s level curve could not be mapped without downbeats",
            Gap::KickAndPercussionAbsent => "kick_salience, hat_salience, onset_density, and crest are absent from SongNotes",
            Gap::SpectralBandsUnmeasured => "low_db, mid_db, and high_db are absent from SongNotes",
            Gap::LiveAndAmbientUnmeasured => "acoustic_live and ambient_sustained are absent from SongNotes",
            Gap::MomentsAbsent => "50 ms MusicalMoment observations are absent from SongNotes",
            Gap::StemsAbsent => "stem separation evidence is absent from SongNotes",
            Gap::SectionsUnlabeled => "section labels (verse/chorus/drop/break) are absent from SongNotes",
            Gap::PhraseNoveltyAbsent => "phrase timbral novelty is absent from SongNotes (set to 0.0)",
            Gap::MixRegionsAbsent => "mix_regions are absent from SongNotes",
            Gap::VoiceCertaintyAggregated => "per-interval voice certainty was aggregated to max per bar",
            Gap::ChromaCertaintyDropped => "per-slice chroma certainty was thresholded and dropped",
            Gap::VoicesUnknownMarkedRisky => "voices were unknown; bars mark vocal_presence=1.0 and vocal_confidence=None",
        };
        f.write_str(text)
    }
}

/// Output of translating a `Song` into a `TrackAnalysis`, with every gap recorded.
#[derive(Debug, Clone)]
pub struct AnalysisReport {
    pub analysis: TrackAnalysis,
    pub gaps: Vec<Gap>,
}

/// Converts a `Song` and its `SongNotes` into a `mixless_protocol::TrackAnalysis`.
pub fn to_analysis(song: &Song, opts: &AnalysisOptions) -> Result<AnalysisReport> {
    let id = i64::try_from(song.id).map_err(|_| Error::InvalidSongId(song.id))?;
    if !song.length.is_finite() || song.length <= 0.0 {
        return Err(Error::InvalidDuration(song.length));
    }
    if opts.sample_rate == 0 {
        return Err(Error::InvalidSampleRate);
    }

    let notes = &song.notes;
    let duration = song.length;
    let mut gaps = vec![
        Gap::SampleRateSupplied,
        Gap::MeterDenominatorAbsent,
        Gap::MomentsAbsent,
        Gap::StemsAbsent,
        Gap::SectionsUnlabeled,
        Gap::MixRegionsAbsent,
    ];
    if notes.loudness.is_some() {
        gaps.push(Gap::LoudnessUnused);
    }
    if notes.ending.is_some() {
        gaps.push(Gap::EndingUnused);
    }
    if song.album.is_some() {
        gaps.push(Gap::AlbumUnused);
    }
    if song.as_is {
        gaps.push(Gap::AsIsUnused);
    }

    let (tempo, downbeats) = build_tempo(notes, duration, &mut gaps);
    let tonal_frames = build_tonal_frames(notes, duration, &mut gaps);
    let (key, camelot, key_confidence) = estimate_song_key(notes, &tonal_frames);
    let sections = build_sections(notes, duration);
    let phrase_boundaries = build_phrases(notes, duration, &mut gaps);
    let bars = build_bars(notes, &downbeats, duration, &tonal_frames, &mut gaps);
    let partial = notes.beats.is_none() || notes.voices.is_none() || notes.level.is_none() || notes.notes.is_none();

    let analysis = TrackAnalysis {
        track_id: TrackId(id),
        duration_sec: duration as f32,
        sample_rate: opts.sample_rate,
        tempo,
        key,
        camelot,
        key_confidence,
        sections,
        phrase_boundaries,
        mix_regions: Vec::new(),
        bars,
        tonal_frames,
        moments: Vec::new(),
        stems: None,
        waveform_path: None,
        partial,
    };
    Ok(AnalysisReport { analysis, gaps })
}

fn sure_beats(notes: &SongNotes, duration: f64) -> Vec<Beat> {
    let mut beats: Vec<Beat> = notes
        .beats
        .iter()
        .flatten()
        .copied()
        .filter(|b| b.time.is_finite() && b.time >= 0.0 && b.time <= duration && b.certainty.is_finite() && b.certainty >= SURE_BEAT)
        .collect();
    beats.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut clean: Vec<Beat> = Vec::with_capacity(beats.len());
    for beat in beats {
        match clean.last_mut() {
            Some(prev) if beat.time - prev.time < MIN_BEAT_STEP => {
                if beat.certainty > prev.certainty {
                    *prev = beat;
                }
            }
            _ => clean.push(beat),
        }
    }
    clean
}

fn build_tempo(notes: &SongNotes, duration: f64, gaps: &mut Vec<Gap>) -> (TempoMap, Vec<f64>) {
    if notes.beats.is_none() {
        gaps.push(Gap::BeatsMissing);
        gaps.push(Gap::MeterAssumed);
        gaps.push(Gap::DownbeatsMissing);
        gaps.push(Gap::TempoUnmeasured);
        return (
            TempoMap {
                global_bpm: 0.0,
                meter_num: 4,
                meter_den: 4,
                segments: Vec::new(),
                beats: Vec::new(),
                downbeats: Vec::new(),
                pulse_confidence: Vec::new(),
            },
            Vec::new(),
        );
    };

    let beats = sure_beats(notes, duration);
    let max_place = beats.iter().map(|b| b.place).max().unwrap_or(0);
    let meter_num = if (2..=7).contains(&max_place) {
        max_place
    } else {
        gaps.push(Gap::MeterAssumed);
        4
    };
    let beat_times: Vec<f32> = beats.iter().map(|b| b.time as f32).collect();
    let downbeats: Vec<f64> = beats.iter().filter(|b| b.place == 1).map(|b| b.time).collect();
    if downbeats.is_empty() {
        gaps.push(Gap::DownbeatsMissing);
    }

    if beats.len() < 2 {
        gaps.push(Gap::BeatsTooFew);
        gaps.push(Gap::TempoUnmeasured);
        return (
            TempoMap {
                global_bpm: 0.0,
                meter_num,
                meter_den: 4,
                segments: Vec::new(),
                beats: ensure_strictly_ascending(beat_times),
                downbeats: ensure_strictly_ascending(downbeats.iter().map(|t| *t as f32).collect()),
                pulse_confidence: Vec::new(),
            },
            downbeats,
        );
    }

    let beat_times = ensure_strictly_ascending(beat_times);
    let downbeat_f32 = ensure_strictly_ascending(downbeats.iter().map(|t| *t as f32).collect());
    let mut bpms = Vec::with_capacity(beats.len().saturating_sub(1));
    let mut seg_bpms: Vec<(f32, f32, f32, f32)> = Vec::new();
    for pair in beats.windows(2) {
        let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else { continue };
        let dt = b.time - a.time;
        if dt <= 0.0 || !dt.is_finite() {
            continue;
        }
        let bpm = 60.0 / dt;
        if !(20.0..=400.0).contains(&bpm) {
            continue;
        }
        bpms.push(bpm);
        let conf = ((a.certainty + b.certainty) * 0.5).clamp(0.0, 1.0) as f32;
        seg_bpms.push((bpm as f32, conf, a.time as f32, b.time as f32));
    }

    let mut segments: Vec<TempoSegment> = Vec::new();
    let mut pulse_confidence: Vec<f32> = Vec::new();
    let mut cur_start = 0usize;
    let mut cur_sum = 0.0f64;
    let mut cur_conf = 0.0f64;
    let mut cur_count = 0usize;
    let mut cur_ref_bpm = 0.0f32;
    for (idx, (bpm, conf, _, _)) in seg_bpms.iter().enumerate() {
        let same = cur_count > 0 && cur_ref_bpm > 0.0 && (*bpm / cur_ref_bpm - 1.0).abs() as f64 <= SEGMENT_BPM_TOL;
        if !same && cur_count > 0 {
            let mean_bpm = (cur_sum / cur_count as f64) as f32;
            let mean_conf = (cur_conf / cur_count as f64).clamp(0.0, 1.0) as f32;
            segments.push(TempoSegment {
                start_beat: cur_start as f32,
                end_beat: idx as f32,
                bpm: mean_bpm,
                confidence: mean_conf,
            });
            pulse_confidence.push(mean_conf);
            cur_start = idx;
            cur_sum = 0.0;
            cur_conf = 0.0;
            cur_count = 0;
        }
        if cur_count == 0 {
            cur_ref_bpm = *bpm;
        }
        cur_sum += f64::from(*bpm);
        cur_conf += f64::from(*conf);
        cur_count += 1;
    }
    if cur_count > 0 {
        let mean_bpm = (cur_sum / cur_count as f64) as f32;
        let mean_conf = (cur_conf / cur_count as f64).clamp(0.0, 1.0) as f32;
        segments.push(TempoSegment {
            start_beat: cur_start as f32,
            end_beat: seg_bpms.len() as f32,
            bpm: mean_bpm,
            confidence: mean_conf,
        });
        pulse_confidence.push(mean_conf);
    }

    bpms.sort_by(f64::total_cmp);
    let global_bpm = bpms.get(bpms.len() / 2).copied().unwrap_or(0.0) as f32;
    if global_bpm <= 0.0 {
        gaps.push(Gap::TempoUnmeasured);
    }

    (
        TempoMap {
            global_bpm,
            meter_num,
            meter_den: 4,
            segments,
            beats: beat_times,
            downbeats: downbeat_f32,
            pulse_confidence,
        },
        downbeats,
    )
}

fn ensure_strictly_ascending(values: Vec<f32>) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::with_capacity(values.len());
    for v in values {
        if !v.is_finite() || v < 0.0 {
            continue;
        }
        if out.last().is_none_or(|prev| v > *prev) {
            out.push(v);
        }
    }
    out
}

fn build_tonal_frames(notes: &SongNotes, duration: f64, gaps: &mut Vec<Gap>) -> Vec<TonalFrame> {
    let Some(slices) = notes.notes.as_deref() else {
        return Vec::new();
    };
    let mut valid: Vec<Chroma> = slices
        .iter()
        .copied()
        .filter(|c| {
            c.certainty.is_finite()
                && c.certainty >= LIKELY
                && c.from.is_finite()
                && c.to.is_finite()
                && c.from >= 0.0
                && c.to > c.from
                && c.from < duration
                && c.strength.iter().all(|s| s.is_finite() && (0.0..=1.0).contains(s))
        })
        .collect();
    if !valid.is_empty() {
        gaps.push(Gap::ChromaCertaintyDropped);
    }
    valid.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut out: Vec<TonalFrame> = Vec::with_capacity(valid.len());
    for slice in valid {
        let start = slice.from as f32;
        let end = slice.to.min(duration) as f32;
        let start = out.last().map_or(start, |prev| start.max(prev.end_sec));
        if end <= start {
            continue;
        }
        let chroma = slice.strength.map(|v| v as f32);
        out.push(TonalFrame { start_sec: start, end_sec: end, chroma });
    }
    out
}

fn estimate_song_key(notes: &SongNotes, frames: &[TonalFrame]) -> (Option<String>, Option<String>, f32) {
    if frames.is_empty() {
        return (None, None, 0.0);
    }
    let mut sum = [0.0f64; 12];
    let mut weight = 0.0f64;
    for frame in frames {
        let w = f64::from(frame.end_sec - frame.start_sec);
        if w <= 0.0 {
            continue;
        }
        for (slot, val) in sum.iter_mut().zip(frame.chroma) {
            *slot += f64::from(val) * w;
        }
        weight += w;
    }
    if weight <= 0.0 {
        return (None, None, 0.0);
    }
    let avg = sum.map(|v| (v / weight) as f32);
    let (key, camelot, raw_conf) = estimate_key(&avg);
    let cert_sum: f64 = notes
        .notes
        .iter()
        .flatten()
        .filter(|c| c.certainty.is_finite() && c.certainty >= LIKELY)
        .map(|c| c.certainty.clamp(0.0, 1.0))
        .sum();
    let cert_count = notes.notes.iter().flatten().filter(|c| c.certainty.is_finite() && c.certainty >= LIKELY).count();
    let avg_cert = if cert_count > 0 { (cert_sum / cert_count as f64) as f32 } else { 0.0 };
    (key, camelot, (raw_conf * avg_cert).clamp(0.0, 1.0))
}

fn build_sections(notes: &SongNotes, duration: f64) -> Vec<Section> {
    let mark = |m: Option<chilpa_chiltuipa_dj_plan::Mark>| {
        m.filter(|m| m.certainty.is_finite() && m.certainty >= LIKELY && m.time.is_finite() && m.time >= 0.0 && m.time <= duration)
            .map(|m| m.time as f32)
    };
    let dur = duration as f32;
    let first = mark(notes.marks.first_sound);
    let intro_end = mark(notes.marks.intro_end);
    let outro_start = mark(notes.marks.outro_start);
    let last = mark(notes.marks.last_sound);
    let mut out = Vec::new();
    let mut push = |start: f32, end: f32, label: SectionLabel| {
        let s = start.max(0.0);
        let e = end.min(dur);
        if e > s {
            out.push(Section { start_sec: s, end_sec: e, label });
        }
    };
    let body_start = first.unwrap_or(0.0);
    let body_end = last.unwrap_or(dur);
    if let Some(f) = first {
        push(0.0, f, SectionLabel::Silence);
    }
    let mid_start = match intro_end {
        Some(ie) if ie > body_start && ie <= body_end => {
            push(body_start, ie, SectionLabel::Intro);
            ie
        }
        _ => body_start,
    };
    let mid_end = match outro_start {
        Some(os) if os >= mid_start && os < body_end => os,
        _ => body_end,
    };
    push(mid_start, mid_end, SectionLabel::Unknown);
    if mid_end < body_end {
        push(mid_end, body_end, SectionLabel::Outro);
    }
    if let Some(l) = last {
        push(l, dur, SectionLabel::Silence);
    }
    out
}

fn build_phrases(notes: &SongNotes, duration: f64, gaps: &mut Vec<Gap>) -> Vec<PhraseBoundary> {
    let Some(phrases) = notes.phrases.as_deref() else {
        return Vec::new();
    };
    let mut out: Vec<PhraseBoundary> = phrases
        .iter()
        .filter(|p| p.time.is_finite() && p.time >= 0.0 && p.time <= duration && p.certainty.is_finite() && p.certainty >= LIKELY)
        .map(|p| PhraseBoundary { time_sec: p.time as f32, confidence: p.certainty.clamp(0.0, 1.0) as f32, novelty: 0.0 })
        .collect();
    if !out.is_empty() {
        gaps.push(Gap::PhraseNoveltyAbsent);
    }
    out.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    out
}

fn build_bars(
    notes: &SongNotes,
    downbeats: &[f64],
    duration: f64,
    tonal_frames: &[TonalFrame],
    gaps: &mut Vec<Gap>,
) -> Vec<BarFeature> {
    let Some(level) = notes.level.as_deref() else {
        return Vec::new();
    };
    if downbeats.len() < 2 {
        gaps.push(Gap::LevelWithoutBars);
        return Vec::new();
    }
    gaps.push(Gap::LevelFinerResolutionLost);
    gaps.push(Gap::KickAndPercussionAbsent);
    gaps.push(Gap::SpectralBandsUnmeasured);
    gaps.push(Gap::LiveAndAmbientUnmeasured);
    match &notes.voices {
        Some(v) if !v.is_empty() => gaps.push(Gap::VoiceCertaintyAggregated),
        Some(_) => {}
        None => gaps.push(Gap::VoicesUnknownMarkedRisky),
    }

    let mut out = Vec::with_capacity(downbeats.len().saturating_sub(1));
    let mut prev_end = 0.0f32;
    for (idx, pair) in downbeats.windows(2).enumerate() {
        let (Some(&raw_start), Some(&raw_end)) = (pair.first(), pair.get(1)) else { continue };
        let start = (raw_start as f32).max(prev_end);
        let end = (raw_end.min(duration)) as f32;
        if end <= start || !start.is_finite() || !end.is_finite() {
            continue;
        }
        prev_end = end;

        let (rms, db) = level_rms_db(level, f64::from(start), f64::from(end));
        let chroma = bar_chroma(tonal_frames, start, end);
        let (vocal_presence, vocal_confidence) = bar_voice(notes.voices.as_deref(), f64::from(start), f64::from(end));
        out.push(BarFeature {
            bar_index: idx as u32,
            start_sec: start,
            end_sec: end,
            rms,
            crest: 0.0,
            low_db: db,
            mid_db: db,
            high_db: db,
            chroma,
            chord: None,
            local_key: None,
            onset_density: 0.0,
            kick_salience: 0.0,
            hat_salience: 0.0,
            vocal_presence,
            vocal_confidence,
            acoustic_live: 0.0,
            ambient_sustained: 0.0,
            energy_slope: 0.0,
            section: SectionLabel::Unknown,
        });
    }
    out
}

fn level_rms_db(level: &[f64], start: f64, end: f64) -> (f32, f32) {
    let i0 = ((start / LEVEL_SECONDS).floor().max(0.0) as usize).min(level.len());
    let i1 = ((end / LEVEL_SECONDS).ceil().max(0.0) as usize).min(level.len());
    let Some(slice) = level.get(i0..i1).filter(|s| !s.is_empty()) else {
        return (0.0, -120.0);
    };
    let mut sum_sq = 0.0f64;
    let mut count = 0usize;
    for &lufs in slice {
        let db = if lufs.is_finite() { lufs.clamp(-120.0, 20.0) } else { -120.0 };
        let amp = 10.0f64.powf(db / 20.0);
        sum_sq += amp * amp;
        count += 1;
    }
    if count == 0 {
        return (0.0, -120.0);
    }
    let rms = (sum_sq / count as f64).sqrt();
    let db = if rms > 1e-6 { 20.0 * rms.log10() } else { -120.0 };
    (rms as f32, db as f32)
}

fn bar_chroma(frames: &[TonalFrame], start: f32, end: f32) -> [f32; 12] {
    let mut sum = [0.0f32; 12];
    let mut weight = 0.0f32;
    let first = frames.partition_point(|f| f.end_sec <= start);
    for frame in frames.get(first..).unwrap_or(&[]) {
        if frame.start_sec >= end {
            break;
        }
        let w = (frame.end_sec.min(end) - frame.start_sec.max(start)).max(0.0);
        if w <= 0.0 {
            continue;
        }
        for (dst, src) in sum.iter_mut().zip(frame.chroma) {
            *dst += src * w;
        }
        weight += w;
    }
    if weight > 0.0 {
        for dst in &mut sum {
            *dst /= weight;
        }
    }
    sum
}

fn bar_voice(voices: Option<&[chilpa_chiltuipa_dj_plan::Voice]>, start: f64, end: f64) -> (f32, Option<f32>) {
    let Some(voices) = voices else {
        return (1.0, None);
    };
    let span = (end - start).max(1e-6);
    let mut covered = 0.0f64;
    let mut max_cert = 0.0f64;
    for v in voices {
        if !v.certainty.is_finite() || v.certainty < SUSPECTED_VOICE || !v.from.is_finite() || !v.to.is_finite() {
            continue;
        }
        let overlap = (v.to.min(end) - v.from.max(start)).max(0.0);
        if overlap > 0.0 {
            covered += overlap;
            max_cert = max_cert.max(v.certainty.clamp(0.0, 1.0));
        }
    }
    let frac = (covered / span).clamp(0.0, 1.0) as f32;
    (frac, Some(max_cert as f32))
}
