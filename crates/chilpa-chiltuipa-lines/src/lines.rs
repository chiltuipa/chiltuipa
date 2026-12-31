//! Extracts sung or rapped lines worth lifting from two separated parts (`vocal`, `music`).
//!
//! Every returned line begins and ends on a silent 20 ms step and never cuts strictly inside any
//! supplied [`WordTime`]. When beats are steady and confident, boundaries also reflect bar and
//! beat structure and hooks are compared on whole-bar offsets; when beats are drifting, doubtful,
//! or missing, the analysis still works using 2-second stretches and reports lower confidence.

use crate::error::Result;
use crate::grid::BeatTrack;
use crate::mashup::slice_db;
use crate::sound::{clean_words, PreparedStems, TwoStems, WordTime};
use crate::vocals::{self, compute_from_prepared, smoothstep, FrameActivity, PhraseScore, VocalMap, SILENT_STEM_DB};
use chilpa_chiltuipa_beats::Beat;

/// Step size for silence-boundary detection, in seconds (20 ms, per `#518`).
pub const SILENCE_STEP_S: f64 = 0.020;

/// Default minimum voice RMS over source music RMS, in dB (refuses weak/leaked voices).
pub const MIN_VOICE_OVER_MUSIC_DB: f32 = -8.0;

/// Below this source-music RMS (dBFS), the backing counts as silent for the weak-voice check.
pub(crate) const SILENT_MUSIC_DB: f32 = -75.0;

/// Preferred shortest duration of a whole line or hook, in seconds.
pub const PREFERRED_MIN_S: f64 = 4.0;

/// Preferred longest duration of a whole line or hook, in seconds.
pub const PREFERRED_MAX_S: f64 = 12.0;

/// Options controlling which lines are kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineOptions {
    /// Minimum duration of a lifted line, in seconds.
    pub min_seconds: f64,
    /// Maximum duration of a lifted line, in seconds.
    pub max_seconds: f64,
    /// Maximum silence gap inside a line before splitting into two separate lines, in seconds.
    pub max_inner_silence: f64,
    /// Minimum mean non-leaked singing certainty across the line (`0..1`).
    pub min_cover: f32,
    /// Minimum `hook` similarity score (`0..1`) to mark a line as a repeating hook.
    pub hook_threshold: f32,
    /// Minimum overall quality (`0..1`) to include a line in the output.
    pub min_quality: f32,
    /// Maximum number of lines returned (highest quality first).
    pub max_lines: usize,
    /// Require a clean silent boundary at both start and end.
    pub require_silent_edges: bool,
    /// Minimum voice RMS minus source music RMS (dB) required to keep a line (ignored when
    /// source music is below `-75` dBFS).
    pub min_voice_over_music_db: f32,
}

impl Default for LineOptions {
    fn default() -> Self {
        Self {
            min_seconds: 0.40,
            max_seconds: 16.0,
            max_inner_silence: 0.30,
            min_cover: 0.35,
            hook_threshold: 0.55,
            min_quality: 0.15,
            max_lines: 12,
            require_silent_edges: true,
            min_voice_over_music_db: MIN_VOICE_OVER_MUSIC_DB,
        }
    }
}

/// Structured reasons why a line was picked (allows future translation without parsing text).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineReason {
    /// Starts and ends in silence (or a reverb dip).
    SilentEdges,
    /// Matches a repeated phrase elsewhere in the stretch.
    RepeatsAsHook,
    /// Does not repeat every bar or two like a loop or leaked riff.
    NotALoop,
    /// Respected supplied word boundaries without cutting inside a word.
    RespectsWords,
    /// Beats were steady and confident.
    OnBeat,
    /// Beats were drifting (e.g. a live drummer).
    DriftingBeat,
    /// No confident beat was available; fixed 2-second stretches were used.
    NoSteadyBeat,
    /// Voice stayed clearly distinct from the music stem.
    DistinctFromMusic,
}

/// One vocal line worth lifting, with times relative to the song (`begins_at` included).
#[derive(Debug, Clone, PartialEq)]
pub struct LiftedLine {
    /// Start time in seconds (at a silent edge, never inside a word).
    pub from: f64,
    /// End time in seconds (at a silent edge, never inside a word).
    pub to: f64,
    /// Overall certainty that this is a clean, liftable vocal line (`0..1`).
    pub confidence: f64,
    /// True when the line comes back elsewhere in the stretch.
    pub is_hook: bool,
    /// Continuous repetition score (`0..1`).
    pub hook_score: f32,
    /// ClubCraft phrase score breakdown.
    pub score: PhraseScore,
    /// Mean non-leaked singing certainty across the line (`0..1`).
    pub vocal_surety: f32,
    /// Structured reason tags.
    pub tags: Vec<LineReason>,
    /// Plain-word explanation for listeners and logs.
    pub reason: String,
}

impl LiftedLine {
    /// Duration of the line in seconds.
    pub fn duration(&self) -> f64 {
        (self.to - self.from).max(0.0)
    }
}

/// Full output of [`find_lines`] / [`find_lines_with`].
#[derive(Debug, Clone, PartialEq)]
pub struct FoundLines {
    /// Lifted lines, best first (never overlapping each other heavily).
    pub lines: Vec<LiftedLine>,
    /// Underlying ClubCraft-compatible vocal map.
    pub vocal_map: VocalMap,
    /// Whether real beats were confident enough to use.
    pub used_beats: bool,
    /// Mean certainty of usable beats (`0.0` when none were used).
    pub beat_certainty: f64,
    /// True when beat intervals were steady (e.g. dance/pop); false for live drift or fallback.
    pub steady_beat: bool,
    /// Plain-word note if no lines were found or if fallback mode was used.
    pub note: Option<String>,
}

/// Fine-grained 20 ms silence/voice activity grid.
pub(crate) struct FineGrid {
    pub step_s: f64,
    pub duration: f64,
    pub sung: Vec<f32>,
    pub silent: Vec<bool>,
    pub loud_db: f32,
}

impl FineGrid {
    /// Builds a 20 ms grid by resampling frame-level STFT vocal activity.
    pub(crate) fn from_prepared(prep: &PreparedStems) -> Self {
        let frames = vocals::analyze_frames(prep, 40.0, 2);
        Self::from_frames(&frames, prep.duration)
    }

    pub(crate) fn from_frames(frames: &FrameActivity, duration: f64) -> Self {
        let step_s = SILENCE_STEP_S;
        if duration <= 0.0 || frames.sung.is_empty() || frames.loud_db < SILENT_STEM_DB {
            let n = if duration > 0.0 {
                (duration / step_s).ceil().clamp(0.0, 200_000.0) as usize
            } else {
                0
            };
            return Self {
                step_s,
                duration: duration.max(0.0),
                sung: vec![0.0; n],
                silent: vec![true; n],
                loud_db: frames.loud_db,
            };
        }
        let n = (duration / step_s).ceil().clamp(1.0, 200_000.0) as usize;
        let frame_s = frames.hop as f64 / frames.sr.max(1.0);
        let mut sung = Vec::with_capacity(n);
        let mut levels_db = Vec::with_capacity(n);
        for k in 0..n {
            let t = (k as f64 + 0.5) * step_s;
            let f_pos = if frame_s > 0.0 { t / frame_s } else { 0.0 };
            let i = (f_pos.floor() as usize).min(frames.sung.len() - 1);
            let i2 = (i + 1).min(frames.sung.len() - 1);
            let frac = (f_pos - i as f64).clamp(0.0, 1.0) as f32;
            let sv = frames.sung[i] * (1.0 - frac) + frames.sung[i2] * frac;
            let lv = frames.levels_db[i] * (1.0 - frac) + frames.levels_db[i2] * frac;
            sung.push(sv);
            levels_db.push(lv);
        }
        // Reverb-aware silence check: non-sung OR dipped >= 9 dB below surrounding ~0.3 s window.
        let half_win = (0.15 / step_s).round() as usize;
        let mut silent = Vec::with_capacity(n);
        for k in 0..n {
            if sung[k] < 0.25 {
                silent.push(true);
                continue;
            }
            let a = k.saturating_sub(half_win);
            let b = (k + half_win + 1).min(n);
            let around = levels_db[a..b].iter().copied().fold(-90.0_f32, f32::max);
            silent.push(levels_db[k] < around - 9.0);
        }
        Self { step_s, duration, sung, silent, loud_db: frames.loud_db }
    }

    pub(crate) fn step_time(&self, idx: usize) -> f64 {
        (idx as f64 * self.step_s).clamp(0.0, self.duration)
    }
}

/// Finds vocal lines worth lifting using default options.
pub fn find_lines(
    stems: &TwoStems<'_>,
    beats: &[Beat],
    words: &[WordTime],
) -> Result<FoundLines> {
    find_lines_with(stems, beats, words, &LineOptions::default())
}

/// Finds vocal lines worth lifting with explicit [`LineOptions`].
pub fn find_lines_with(
    stems: &TwoStems<'_>,
    beats: &[Beat],
    words: &[WordTime],
    options: &LineOptions,
) -> Result<FoundLines> {
    let prep = stems.prepare()?;
    let bt = BeatTrack::from_beats(beats, prep.begins_at, prep.duration);
    let vocal_map = compute_from_prepared(&prep, &bt);
    let fine = FineGrid::from_prepared(&prep);
    let local_words = localise_words(words, prep.begins_at, prep.duration);
    let note = if !bt.has_beats {
        Some("No steady beat was found; timing uses fixed 2-second stretches.".to_string())
    } else if !bt.steady {
        Some("Beat tempo drifts (live feel); line edges follow silence.".to_string())
    } else {
        None
    };

    if fine.silent.is_empty() || fine.loud_db < SILENT_STEM_DB {
        return Ok(FoundLines {
            lines: Vec::new(),
            vocal_map,
            used_beats: bt.has_beats,
            beat_certainty: bt.certainty,
            steady_beat: bt.steady,
            note: Some("No voice was detected above the silence floor.".to_string()),
        });
    }

    let raw_spans = collect_active_spans(&fine, options.max_inner_silence);
    let max_steps = (options.max_seconds.max(options.min_seconds) / fine.step_s).floor().max(1.0) as usize;
    let min_steps = (options.min_seconds.max(0.0) / fine.step_s).ceil().max(1.0) as usize;
    let mut spans = Vec::new();
    for (s_idx, e_idx) in raw_spans {
        split_long_span(&fine, s_idx, e_idx, max_steps, min_steps, &local_words, &mut spans);
    }
    let mut lines: Vec<LiftedLine> = Vec::new();
    for (s_idx, e_idx) in spans {
        let Some((from, to, start_silent, end_silent)) =
            snap_to_safe_bounds(&fine, s_idx, e_idx, &local_words, options.require_silent_edges)
        else {
            continue;
        };
        let len_s = to - from;
        if len_s < options.min_seconds || len_s > options.max_seconds {
            continue;
        }
        if let Some(line) = score_line(&prep, &fine, &vocal_map, &bt, from, to, start_silent, end_silent, !local_words.is_empty(), options) {
            lines.push(line);
        }
    }

    lines.sort_by(|a, b| b.confidence.total_cmp(&a.confidence).then_with(|| a.from.total_cmp(&b.from)));
    dedup_overlapping_lines(&mut lines);
    lines.truncate(options.max_lines);

    let final_note = if lines.is_empty() {
        Some("No clean vocal line met the silence, clarity and loudness rules.".to_string())
    } else {
        note
    };

    Ok(FoundLines {
        lines,
        vocal_map,
        used_beats: bt.has_beats,
        beat_certainty: bt.certainty,
        steady_beat: bt.steady,
        note: final_note,
    })
}

fn dedup_overlapping_lines(lines: &mut Vec<LiftedLine>) {
    let mut kept: Vec<LiftedLine> = Vec::with_capacity(lines.len());
    for cand in lines.drain(..) {
        let c_dur = cand.duration();
        let heavy_overlap = kept.iter().any(|k| {
            let ov = (cand.to.min(k.to) - cand.from.max(k.from)).max(0.0);
            let shorter = c_dur.min(k.duration());
            shorter <= 1e-6 || ov >= 0.5 * shorter
        });
        if !heavy_overlap {
            kept.push(cand);
        }
    }
    *lines = kept;
}

fn localise_words(words: &[WordTime], begins_at: f64, duration: f64) -> Vec<WordTime> {
    let shifted: Vec<WordTime> = words
        .iter()
        .map(|w| WordTime { from: w.from - begins_at, to: w.to - begins_at })
        .collect();
    clean_words(&shifted, duration)
}

/// Groups active 20 ms steps into contiguous spans, bridging brief internal dips up to `max_gap_s`.
fn collect_active_spans(fine: &FineGrid, max_gap_s: f64) -> Vec<(usize, usize)> {
    let max_gap_steps = (max_gap_s.max(0.0) / fine.step_s).round() as usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    let n = fine.silent.len();
    while i < n {
        if fine.silent[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut last_active = i;
        i += 1;
        while i < n {
            if !fine.silent[i] {
                last_active = i;
                i += 1;
            } else if i - last_active <= max_gap_steps {
                i += 1;
            } else {
                break;
            }
        }
        // End index is exclusive: last_active + 1.
        spans.push((start, (last_active + 1).min(n)));
    }
    spans
}

/// Splits an active span exceeding `max_steps` at its longest safe silent breath gap so long
/// continuous verses (e.g. rapid rap or nonstop pop singing with < 0.30 s breaths) yield clean
/// liftable lines instead of being discarded whole.
fn split_long_span(
    fine: &FineGrid,
    s_idx: usize,
    e_idx: usize,
    max_steps: usize,
    min_steps: usize,
    words: &[WordTime],
    out: &mut Vec<(usize, usize)>,
) {
    if e_idx.saturating_sub(s_idx) <= max_steps {
        out.push((s_idx, e_idx));
        return;
    }
    let lo = s_idx.saturating_add(min_steps);
    let hi = e_idx.saturating_sub(min_steps);
    if lo >= hi {
        out.push((s_idx, e_idx));
        return;
    }
    // Prefer splitting near the midpoint among silent runs so pieces stay balanced and avoid
    // peeling off tiny fragments; only choose a gap that does not fall strictly inside a word.
    let mid = s_idx + (e_idx - s_idx) / 2;
    let span_len = (e_idx - s_idx).max(1) as f64;
    let mut best: Option<(usize, usize, f64)> = None;
    let mut i = lo;
    while i < hi {
        if !fine.silent[i] {
            i += 1;
            continue;
        }
        let rs = i;
        while i < hi && fine.silent[i] {
            i += 1;
        }
        let re = i;
        // Pick a step inside the silent run that does not lie strictly inside any word
        // (preferring the midpoint of the run, falling back to any safe step such as a shared
        // boundary between touching words).
        let mid_run = rs + (re - rs) / 2;
        let is_safe = |idx: usize| {
            let t = fine.step_time(idx);
            !words.iter().any(|w| t > w.from && t < w.to)
        };
        let split_at = if is_safe(mid_run) {
            Some(mid_run)
        } else {
            (rs..re).filter(|&idx| is_safe(idx)).min_by_key(|&idx| idx.abs_diff(mid_run))
        };
        let Some(split_at) = split_at else {
            continue;
        };
        let run_len = (re - rs) as f64;
        let dist = (split_at as f64 - mid as f64).abs() / span_len;
        let score = run_len - dist * 4.0;
        if best.is_none_or(|(_, _, bs)| score > bs) {
            best = Some((rs, re, score));
        }
    }
    let Some((rs, re, _)) = best else {
        out.push((s_idx, e_idx));
        return;
    };
    let mut left_end = rs;
    while left_end > s_idx && fine.silent[left_end - 1] {
        left_end -= 1;
    }
    let mut right_start = re;
    while right_start < e_idx && fine.silent[right_start] {
        right_start += 1;
    }
    if left_end <= s_idx || right_start >= e_idx || (left_end == s_idx && right_start == e_idx) {
        out.push((s_idx, e_idx));
        return;
    }
    // Guard against degenerate non-shrinking recursion.
    if left_end.saturating_sub(s_idx) < e_idx.saturating_sub(s_idx) {
        split_long_span(fine, s_idx, left_end, max_steps, min_steps, words, out);
    }
    if e_idx.saturating_sub(right_start) < e_idx.saturating_sub(s_idx) {
        split_long_span(fine, right_start, e_idx, max_steps, min_steps, words, out);
    }
}

/// Adjusts a raw active span `[s_idx, e_idx)` so both edges are silent 20 ms steps and neither
/// edge lies strictly inside any word span. Returns local `(from, to, start_silent, end_silent)`.
fn snap_to_safe_bounds(
    fine: &FineGrid,
    s_idx: usize,
    e_idx: usize,
    words: &[WordTime],
    require_silent_edges: bool,
) -> Option<(f64, f64, bool, bool)> {
    let n = fine.silent.len();
    if n == 0 || s_idx >= e_idx || e_idx > n {
        return None;
    }

    // Start: step backward to the nearest silent step (so the cut begins in silence).
    let mut start_idx = s_idx;
    let mut start_silent = false;
    if start_idx > 0 && fine.silent[start_idx - 1] {
        start_idx -= 1;
        start_silent = true;
    } else if fine.silent[start_idx] {
        start_silent = true;
    } else {
        // Walk backwards looking for silence; if none exists, audio was cut mid-line at t=0.
        let mut k = start_idx;
        while k > 0 {
            k -= 1;
            if fine.silent[k] {
                start_idx = k;
                start_silent = true;
                break;
            }
        }
    }

    // End: step forward to the nearest silent step.
    let mut end_idx = e_idx;
    let mut end_silent = false;
    if end_idx < n && fine.silent[end_idx] {
        end_silent = true;
    } else {
        let mut k = end_idx;
        while k < n {
            if fine.silent[k] {
                end_idx = k;
                end_silent = true;
                break;
            }
            k += 1;
        }
    }

    // Respect word times: push edges outward past any enclosing word, keeping silence if present.
    let mut from = fine.step_time(start_idx);
    let mut to = if end_idx >= n {
        fine.duration
    } else {
        fine.step_time(end_idx)
    };

    // Iterate to handle adjacent words after pushing outward.
    for _ in 0..words.len().saturating_add(1) {
        let mut moved = false;
        if let Some(w) = words.iter().find(|w| from > w.from && from < w.to) {
            from = w.from.clamp(0.0, fine.duration);
            let k_edge = ((from / fine.step_s).floor() as usize).min(n - 1);
            if fine.silent[k_edge] {
                // Rest right on the shared word boundary when it is silent there.
                start_silent = true;
            } else {
                let mut k = k_edge;
                while k > 0 && !fine.silent[k] {
                    k -= 1;
                }
                if fine.silent[k] {
                    from = fine.step_time(k);
                    start_silent = true;
                } else {
                    start_silent = false;
                }
            }
            moved = true;
        }
        if let Some(w) = words.iter().find(|w| to > w.from && to < w.to) {
            to = w.to.clamp(0.0, fine.duration);
            let k_edge = ((to / fine.step_s).floor() as usize).min(n - 1);
            if fine.silent[k_edge] {
                // Rest right on the shared word boundary when it is silent there.
                end_silent = true;
            } else {
                let mut k = ((to / fine.step_s).ceil() as usize).min(n);
                while k < n && !fine.silent[k] {
                    k += 1;
                }
                if k < n && fine.silent[k] {
                    to = fine.step_time(k);
                    end_silent = true;
                } else {
                    end_silent = false;
                }
            }
            moved = true;
        }
        if !moved {
            break;
        }
    }

    from = from.clamp(0.0, fine.duration);
    to = to.clamp(0.0, fine.duration);
    if to <= from {
        return None;
    }

    // Final invariant: never land strictly inside any cleaned word span.
    if words.iter().any(|w| (from > w.from && from < w.to) || (to > w.from && to < w.to)) {
        return None;
    }

    if require_silent_edges && (!start_silent || !end_silent) {
        return None;
    }

    Some((from, to, start_silent, end_silent))
}

/// Returns a `0..1` preference weight favouring whole lines and hooks of 4 to 12 seconds over
/// shorter fragments and longer rambling spans.
fn duration_weight(len_s: f32) -> f32 {
    let min_p = PREFERRED_MIN_S as f32;
    let max_p = PREFERRED_MAX_S as f32;
    if len_s < min_p {
        0.35 + 0.65 * smoothstep((len_s - 0.4) / (min_p - 0.4))
    } else if len_s <= max_p {
        1.0
    } else {
        1.0 - 0.35 * smoothstep((len_s - max_p) / 4.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn score_line(
    prep: &PreparedStems,
    fine: &FineGrid,
    vm: &VocalMap,
    bt: &BeatTrack,
    from: f64,
    to: f64,
    start_silent: bool,
    end_silent: bool,
    had_words: bool,
    options: &LineOptions,
) -> Option<LiftedLine> {
    let begins_at = prep.begins_at;
    let sa = ((from * prep.rate).floor() as usize).min(prep.vocal.len());
    let sb = ((to * prep.rate).ceil() as usize).clamp(sa, prep.vocal.len());
    let voice_db = slice_db(&prep.vocal[sa..sb]);
    let mb = sb.min(prep.music.len());
    let ma = sa.min(mb);
    let music_db = slice_db(&prep.music[ma..mb]);
    if voice_db < SILENT_MUSIC_DB
        || (music_db > SILENT_MUSIC_DB && voice_db - music_db < options.min_voice_over_music_db)
    {
        return None;
    }

    let i0 = ((from / fine.step_s).floor() as usize).min(fine.sung.len());
    let i1 = ((to / fine.step_s).ceil() as usize).clamp(i0, fine.sung.len());
    if i1 <= i0 {
        return None;
    }
    let slice = &fine.sung[i0..i1];
    let cover = slice.iter().sum::<f32>() / slice.len().max(1) as f32;
    let active_vals: Vec<f32> = slice.iter().copied().filter(|&v| v >= 0.25).collect();
    if active_vals.is_empty() {
        return None;
    }
    let vocal_surety = active_vals.iter().sum::<f32>() / active_vals.len() as f32;
    if vocal_surety < options.min_cover {
        return None;
    }

    let step_s = (bt.beat_at(from) * f64::from(vocals::STEPS_PER_BEAT)).floor() as i32;
    let step_e = (bt.beat_at(to) * f64::from(vocals::STEPS_PER_BEAT)).ceil() as i32;
    let step_len = step_e.saturating_sub(step_s).max(1);
    let align = if bt.has_beats && bt.steady {
        vm.steps_per_bar()
    } else {
        vocals::STEPS_PER_BEAT
    };
    let hook = vm.hook_between(step_s, step_len, align);
    let lyrical = vm.lyrical_span(step_s, step_len);
    let start_score = if start_silent { 1.0 } else { 0.0 };
    let end_score = if end_silent { 1.0 } else { 0.0 };
    // Strongly favour whole lines and hooks of 4 to 12 seconds over shorter fragments.
    let len_s = (to - from) as f32;
    let dur_factor = duration_weight(len_s);
    let quality = smoothstep(cover / 0.5)
        * (0.25 + 0.75 * lyrical)
        * (0.2 + 0.8 * start_score)
        * (0.5 + 0.5 * end_score)
        * (0.45 + 0.55 * hook)
        * dur_factor;

    if quality < options.min_quality {
        return None;
    }

    // Beat certainty gently scales confidence (still works when beats are missing/doubtful).
    let beat_factor = if !bt.has_beats {
        0.82
    } else if !bt.steady {
        0.92
    } else {
        0.92 + 0.08 * bt.certainty
    };
    let confidence = (f64::from(quality) * beat_factor).clamp(0.0, 1.0);
    let is_hook = hook >= options.hook_threshold;

    let mut tags = Vec::new();
    let mut parts = Vec::new();
    if is_hook {
        tags.push(LineReason::RepeatsAsHook);
        parts.push("repeats as a hook");
    }
    if start_silent && end_silent {
        tags.push(LineReason::SilentEdges);
        parts.push("starts and ends in silence");
    }
    if vocal_surety >= 0.7 {
        tags.push(LineReason::DistinctFromMusic);
        parts.push("clear voice distinct from music");
    }
    if lyrical >= 0.6 {
        tags.push(LineReason::NotALoop);
    } else {
        parts.push("sounds somewhat repetitive");
    }
    if had_words {
        tags.push(LineReason::RespectsWords);
        parts.push("respects word boundaries");
    }
    if !bt.has_beats {
        tags.push(LineReason::NoSteadyBeat);
        parts.push("no steady beat found");
    } else if !bt.steady {
        tags.push(LineReason::DriftingBeat);
        parts.push("tempo drifts");
    } else {
        tags.push(LineReason::OnBeat);
    }

    let reason = if parts.is_empty() {
        "Sung line".to_string()
    } else {
        let mut s = parts.join(", ");
        if let Some(first) = s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        s
    };

    let from_out = (begins_at + from).clamp(begins_at, begins_at + fine.duration);
    let to_out = (begins_at + to).clamp(from_out, begins_at + fine.duration);

    Some(LiftedLine {
        from: from_out,
        to: to_out,
        confidence,
        is_hook,
        hook_score: hook,
        score: PhraseScore { cover, start: start_score, end: end_score, lyrical, hook, quality },
        vocal_surety,
        tags,
        reason,
    })
}
